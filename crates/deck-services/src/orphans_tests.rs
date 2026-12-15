//! Der Dienst gegen ein simuliertes System: Datei, Wartezeit, Beenden samt Nachweis.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use deck_core::orphans::model::unix_to_filetime;
use deck_core::orphans::{END_AFTER_S, Key, ProcDetails, ProcRow};

use super::{ACCESS_DENIED, OrphanWatch, ProcSource, SCAN_EVERY, SCAN_PAUSE_MAX, scan_pause};

const T0: f64 = 1_800_000_000.0;

#[derive(Default)]
struct FakeSys {
    procs: Mutex<Vec<ProcRow>>,
    ports: Mutex<Vec<(u32, u16)>>,
    killed: Mutex<Vec<Key>>,
    immortal: HashSet<u32>,
    denied: HashSet<u32>,
    /// Herkunftsmarke je PID (aus der Umgebung) und welche PIDs danach gefragt wurden.
    markers: Mutex<HashMap<u32, (u32, i64)>>,
    marker_reads: Mutex<Vec<u32>>,
}

impl FakeSys {
    fn add(&self, pid: u32, ppid: u32, exe: &str, started: f64) {
        self.procs.lock().unwrap().push(ProcRow { pid, ppid, exe: exe.into(), start: Some(unix_to_filetime(started)) });
    }
    fn remove(&self, pid: u32) {
        self.procs.lock().unwrap().retain(|p| p.pid != pid);
        self.ports.lock().unwrap().retain(|(p, _)| *p != pid);
    }
}

impl ProcSource for FakeSys {
    fn snapshot(&self) -> Option<Vec<ProcRow>> {
        Some(self.procs.lock().unwrap().clone())
    }
    fn details(&self, pid: u32, start: u64) -> Option<ProcDetails> {
        self.running(pid, start).then(|| ProcDetails { cmdline: Some(format!("node server-{pid}.js")), image: None, session: Some(1) })
    }
    fn listening(&self) -> Option<Vec<(u32, u16)>> {
        Some(self.ports.lock().unwrap().clone())
    }
    fn terminate(&self, pid: u32, start: u64) -> Result<bool, String> {
        if !self.running(pid, start) {
            return Ok(false);
        }
        if self.denied.contains(&pid) {
            return Err(ACCESS_DENIED.into());
        }
        self.killed.lock().unwrap().push((pid, start));
        if !self.immortal.contains(&pid) {
            self.remove(pid);
        }
        Ok(true)
    }
    fn running(&self, pid: u32, start: u64) -> bool {
        self.procs.lock().unwrap().iter().any(|p| p.pid == pid && p.start == Some(start))
    }
    fn wait_any_exit(&self, _: &[Key], _: Duration) -> bool {
        false
    }
    fn marker(&self, pid: u32, start: u64) -> Option<(u32, i64)> {
        self.marker_reads.lock().unwrap().push(pid);
        self.running(pid, start).then(|| self.markers.lock().unwrap().get(&pid).copied()).flatten()
    }
}

/// Agent A2 (Shell 100) mit node 102 (Port 3000) und dessen Kind 103; dann Fenster zu.
fn setup(sys: FakeSys) -> (tempfile::TempDir, Arc<FakeSys>, OrphanWatch) {
    let tmp = tempfile::tempdir().unwrap();
    let state = tmp.path().join("state");
    std::fs::create_dir_all(&state).unwrap();
    let pidfile = format!(r#"{{"pid":100,"created":{},"slot":"A2"}}"#, unix_to_filetime(T0));
    std::fs::write(state.join("A2.wtpid"), pidfile).unwrap();
    let sys = Arc::new(sys);
    sys.add(100, 1, "pwsh.exe", T0);
    sys.add(101, 100, "claude.exe", T0 + 1.0);
    sys.add(102, 101, "node.exe", T0 + 2.0);
    sys.add(103, 102, "node.exe", T0 + 3.0);
    sys.ports.lock().unwrap().push((103, 3000));
    let w = OrphanWatch::new(sys.clone(), tmp.path(), &state);
    w.scan(T0 + 10.0);
    sys.remove(100);
    sys.remove(101);
    w.scan(T0 + 12.0);
    (tmp, sys, w)
}

fn key(pid: u32, started: f64) -> Key {
    (pid, unix_to_filetime(started))
}

/// Wann die Wartezeit nach dem Schließen (bei T0 + 12) um ist.
const DUE: f64 = T0 + 12.0 + END_AFTER_S;

#[test]
fn a_closed_agents_processes_land_in_the_file_and_survive_a_deck_restart() {
    let (tmp, _sys, w) = setup(FakeSys::default());
    assert_eq!(w.tracker().orphans().len(), 2);
    let again = OrphanWatch::new(Arc::new(FakeSys::default()), tmp.path(), &tmp.path().join("state"));
    assert_eq!(again.tracker().orphans().len(), 2);
}

#[test]
fn nothing_is_ended_before_the_wait_is_over() {
    let (_tmp, sys, w) = setup(FakeSys::default());
    assert!(w.end_abandoned(DUE - 1.0).is_empty());
    assert!(sys.killed.lock().unwrap().is_empty());
}

#[test]
fn after_the_wait_the_tree_is_ended_top_down_with_exact_start_times() {
    let (_tmp, sys, w) = setup(FakeSys::default());
    let ended = w.end_abandoned(DUE);
    assert_eq!(*sys.killed.lock().unwrap(), vec![key(102, T0 + 2.0), key(103, T0 + 3.0)]);
    assert_eq!(ended.len(), 1);
    let e = &ended[0];
    assert_eq!((e.slot.as_str(), e.program.as_str(), e.pids.clone(), e.ports.clone()), ("A2", "node", vec![102, 103], vec![3000]));
    assert_eq!(e.result, Ok(()));
    assert!(w.end_abandoned(DUE + 5.0).is_empty(), "weg ist weg");
}

#[test]
fn a_slot_that_was_opened_again_keeps_its_servers() {
    let (tmp, sys, w) = setup(FakeSys::default());
    let state = tmp.path().join("state");
    std::fs::write(state.join("A2.wtpid"), format!(r#"{{"pid":300,"created":{},"slot":"A2"}}"#, unix_to_filetime(T0 + 15.0))).unwrap();
    sys.add(300, 1, "pwsh.exe", T0 + 15.0);
    w.scan(T0 + 16.0);
    assert!(w.end_abandoned(DUE + 60.0).is_empty());
    assert!(sys.killed.lock().unwrap().is_empty());
}

#[test]
fn a_process_that_survives_is_reported_once_and_not_tried_again() {
    let (_tmp, sys, w) = setup(FakeSys { immortal: HashSet::from([103]), ..FakeSys::default() });
    let ended = w.end_abandoned(DUE);
    let err = ended[0].result.clone().unwrap_err();
    assert!(err.contains("läuft noch: PID 103"), "{err}");
    assert!(err.contains("Port noch belegt :3000 (PID 103)"), "{err}");
    let tries = sys.killed.lock().unwrap().len();
    // 103 ist jetzt selbst die Wurzel, scheitert einmal und bleibt dann liegen.
    let again = w.end_abandoned(DUE + 10.0);
    assert_eq!(again.len(), 1);
    assert!(w.end_abandoned(DUE + 20.0).is_empty(), "kein dritter Versuch");
    assert_eq!(sys.killed.lock().unwrap().len(), tries + 1);
}

#[test]
fn access_denied_reads_as_such() {
    let (_tmp, _sys, w) = setup(FakeSys { denied: HashSet::from([102]), ..FakeSys::default() });
    let err = w.end_abandoned(DUE)[0].result.clone().unwrap_err();
    assert!(err.contains("PID 102: kein Zugriff (läuft erhöht?)"), "{err}");
}

#[test]
fn a_server_whose_launching_tool_shell_vanished_unseen_is_found_by_its_marker_and_ended() {
    let tmp = tempfile::tempdir().unwrap();
    let state = tmp.path().join("state");
    std::fs::create_dir_all(&state).unwrap();
    let created = unix_to_filetime(T0) as i64;
    std::fs::write(state.join("B3.wtpid"), format!(r#"{{"pid":200,"created":{created},"slot":"B3"}}"#)).unwrap();
    let sys = Arc::new(FakeSys::default());
    sys.add(150, 1, "explorer.exe", T0 - 500.0);
    sys.add(200, 1, "pwsh.exe", T0);
    sys.add(201, 200, "claude.exe", T0 + 1.0);
    // Die Werkzeug-Shell 202 hat node 203 abgesetzt und war weg, bevor jemand hinsah.
    sys.add(203, 202, "node.exe", T0 + 5.0);
    sys.ports.lock().unwrap().push((203, 5173));
    sys.markers.lock().unwrap().extend([(201, (200, created)), (203, (200, created))]);
    let w = OrphanWatch::new(sys.clone(), tmp.path(), &state);
    w.scan(T0 + 6.0);
    w.scan(T0 + 7.0);
    let reads = sys.marker_reads.lock().unwrap().clone();
    assert_eq!(reads, vec![203], "nur der nicht zugeordnete, junge Prozess, und nur einmal");
    sys.remove(200);
    sys.remove(201);
    w.scan(T0 + 8.0);
    let ended = w.end_abandoned(T0 + 8.0 + END_AFTER_S);
    assert_eq!((ended[0].slot.as_str(), ended[0].ports.clone()), ("B3", vec![5173]));
    assert_eq!(*sys.killed.lock().unwrap(), vec![key(203, T0 + 5.0)]);
}

#[test]
fn a_slow_process_list_is_looked_at_less_often() {
    assert_eq!(scan_pause(Duration::from_millis(8)), SCAN_EVERY, "schnell: der feste Takt");
    assert_eq!(scan_pause(Duration::from_millis(60)), Duration::from_secs(6));
    assert_eq!(scan_pause(Duration::from_secs(5)), SCAN_PAUSE_MAX);
    assert!(SCAN_PAUSE_MAX.as_secs_f64() < deck_core::orphans::tracker::STALE_SEEN_S, "sonst gälte jede geschlossene Shell als vor dem letzten Blick geschlossen");
}
