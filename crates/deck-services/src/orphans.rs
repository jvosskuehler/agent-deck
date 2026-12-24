//! Prozesse geschlossener Chats als Dienst: Schnappschuss der Prozesse, Merker
//! fortschreiben und auf der Platte halten, Waisen gezielt beenden und nachprüfen.
//!
//! Die Regeln (wer gehört zu welchem Agenten, was ist geschützt, was wann beendet wird)
//! stehen in `deck_core::orphans` und sind dort getestet. Die Herkunftsmarke
//! (`AGENT_DECK_SHELL`, `deck_core::orphans::marker`) liest [`ProcSource::marker`] aus der
//! Umgebung eines Prozesses. Hier ist nur die Verdrahtung;
//! alles, was das System liest oder verändert, geht über [`ProcSource`]. Die App ruft
//! [`OrphanWatch::scan`] in einem eigenen Thread (alle paar Sekunden, siehe [`scan_pause`],
//! und sofort, wenn eine Agenten-Shell endet, siehe [`OrphanWatch::wait`]), nie im
//! 400-ms-Takt der Oberfläche.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use deck_core::orphans::rules::exe_stem;
use deck_core::orphans::{Key, ORPHANS_FILE, ProcDetails, ProcRow, Saved, ShellId, Tracker, abandoned, kill_order, marker_in_env};
use deck_core::paths::{atomic_write, load_json};
use deck_core::wt;

/// Auch ohne Änderung so oft (s) speichern, solange Agenten leben: der letzte Blick auf
/// eine Shell ist nach einem Neustart des Decks die beste Schätzung fürs Schließen.
const SAVE_EVERY_S: f64 = 60.0;
/// Bei laufender Arbeit ändert sich der Merker mit jedem Befehl eines Agenten: dann
/// gesammelt. Geht ein Fenster auf oder zu, sofort.
const SAVE_CHANGES_S: f64 = 15.0;
/// Fehlertext von [`ProcSource::terminate`] für „kein Zugriff“.
pub const ACCESS_DENIED: &str = "access-denied";
/// So lange (s) wartet das Beenden darauf, dass alle Prozesse weg und die Ports frei sind.
const VERIFY_S: f64 = 3.0;

/// So oft schaut der Scan ohne besonderen Anlass hin, wenn das System die Prozessliste
/// schnell liefert.
pub const SCAN_EVERY: Duration = Duration::from_secs(5);
/// Längste Pause zwischen zwei Blicken. Unter `tracker::STALE_SEEN_S`: ein älterer letzter
/// Blick auf eine Shell gälte als „das Deck lief nicht“.
pub const SCAN_PAUSE_MAX: Duration = Duration::from_secs(8);

/// Pause nach einem Blick, der `took` gedauert hat: der Scan soll möglichst nur ein
/// Hundertstel eines Kerns kosten. Die Prozessliste ist sonst in Millisekunden da, kann aber um das
/// Dreißigfache langsamer werden (gemessen Dez. 2026: 160 ms, weil ein fremdes Programm
/// 170 000 beendete Threads offen hielt); bei festem Takt fraß der Scan dann einen
/// Zehntelkern.
pub fn scan_pause(took: Duration) -> Duration {
    (took * 100).clamp(SCAN_EVERY, SCAN_PAUSE_MAX)
}

/// Was der Dienst vom System braucht. Tests reichen eine Attrappe herein; die echte
/// Fassung ist [`Win32Source`].
pub trait ProcSource: Send + Sync {
    /// Alle Prozesse; `None` = nicht lesbar (dann bleibt der Merker, wie er ist).
    fn snapshot(&self) -> Option<Vec<ProcRow>>;
    /// Kommandozeile und Sitzung; `None` = nicht mehr derselbe Prozess.
    fn details(&self, pid: u32, start: u64) -> Option<ProcDetails>;
    /// `(PID, Port)` aller lauschenden TCP-Sockets.
    fn listening(&self) -> Option<Vec<(u32, u16)>>;
    /// Genau diesen Prozess beenden. `Ok(true)` = beendet, `Ok(false)` = lief schon nicht mehr.
    fn terminate(&self, pid: u32, start: u64) -> Result<bool, String>;
    /// Läuft genau dieser Prozess noch?
    fn running(&self, pid: u32, start: u64) -> bool;
    /// Warten, bis einer dieser Prozesse endet (`true`) oder die Zeit um ist (`false`).
    fn wait_any_exit(&self, procs: &[Key], timeout: Duration) -> bool;
    /// Die Herkunftsmarke aus der Umgebung dieses Prozesses (PID und `created` der Shell);
    /// `None` = keine Marke, kein Zugriff oder nicht mehr derselbe Prozess.
    fn marker(&self, pid: u32, start: u64) -> Option<(u32, i64)>;
}

/// Die echte Fassung über `deck_win`.
#[derive(Clone, Copy, Debug, Default)]
pub struct Win32Source;

impl ProcSource for Win32Source {
    fn snapshot(&self) -> Option<Vec<ProcRow>> {
        let list = deck_win::procs::processes()?;
        Some(list.into_iter().map(|p| ProcRow { pid: p.pid, ppid: p.parent_pid, exe: p.exe, start: p.start }).collect())
    }
    fn details(&self, pid: u32, start: u64) -> Option<ProcDetails> {
        let d = deck_win::proc_scan::details(pid, start)?;
        Some(ProcDetails { cmdline: d.cmdline, image: d.image, session: d.session })
    }
    fn listening(&self) -> Option<Vec<(u32, u16)>> {
        deck_win::tcp_listen::listening()
    }
    fn terminate(&self, pid: u32, start: u64) -> Result<bool, String> {
        match deck_win::proc_scan::terminate_exact(pid, start) {
            Ok(t) => Ok(t == deck_win::proc_scan::Terminated::Killed),
            Err(e) if deck_win::proc_scan::is_access_denied(&e) => Err(ACCESS_DENIED.into()),
            Err(e) => Err(e.to_string()),
        }
    }
    fn running(&self, pid: u32, start: u64) -> bool {
        deck_win::procs::process_start(pid) == Some(start)
    }
    fn wait_any_exit(&self, procs: &[Key], timeout: Duration) -> bool {
        deck_win::proc_scan::wait_any_exit(procs, timeout.as_millis().min(u128::from(u32::MAX)) as u32)
    }
    fn marker(&self, pid: u32, start: u64) -> Option<(u32, i64)> {
        marker_in_env(&deck_win::proc_env::environment(pid, start)?)
    }
}

struct Inner {
    tracker: Tracker,
    /// Lauschende Ports je PID, nur gelesen, solange es Waisen gibt.
    ports: HashMap<u32, Vec<u16>>,
    last_save: f64,
    /// Geändert, aber noch nicht gespeichert.
    unsaved: bool,
    /// Wurzeln, deren Beenden gescheitert ist: kein zweiter Versuch, kein zweites Log.
    given_up: HashSet<Key>,
}

/// Ein beendetes Ziel, für das Log der App (ohne Kommandozeile: die kann Geheimnisse tragen).
#[derive(Debug, Clone, PartialEq)]
pub struct Ended {
    pub slot: String,
    /// Programm der Wurzel ohne Endung (`node`).
    pub program: String,
    pub pids: Vec<u32>,
    pub ports: Vec<u16>,
    /// `Err` = Grund, warum nicht alles weg ist.
    pub result: Result<(), String>,
}

/// Der Dienst. Teilbar zwischen Scan-Thread und App.
pub struct OrphanWatch {
    src: Arc<dyn ProcSource>,
    state_dir: PathBuf,
    file: PathBuf,
    inner: Mutex<Inner>,
}

/// Die Agenten laut `.wtpid`-Dateien im State-Ordner.
pub fn read_shells(state_dir: &Path) -> Vec<ShellId> {
    let Ok(rd) = fs::read_dir(state_dir) else { return Vec::new() };
    let mut out = Vec::new();
    for e in rd.flatten() {
        let Ok(name) = e.file_name().into_string() else { continue };
        let Some(slot) = name.strip_suffix(wt::PID_SUFFIX) else { continue };
        if let Some((pid, created)) = load_json(&e.path()).as_ref().and_then(wt::parse_pidfile) {
            out.push(ShellId { slot: slot.to_string(), pid, created });
        }
    }
    out
}

impl OrphanWatch {
    /// `app_dir` hält `orphans.json`, `state_dir` die `.wtpid`-Dateien.
    pub fn new(src: Arc<dyn ProcSource>, app_dir: &Path, state_dir: &Path) -> OrphanWatch {
        let file = app_dir.join(ORPHANS_FILE);
        let saved = fs::read(&file).map(|b| Saved::parse(&b)).unwrap_or_default();
        OrphanWatch {
            src,
            state_dir: state_dir.to_path_buf(),
            file,
            inner: Mutex::new(Inner { tracker: Tracker::from_saved(saved), ports: HashMap::new(), last_save: 0.0, unsaved: false, given_up: HashSet::new() }),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Einmal hinschauen und den Merker fortschreiben.
    pub fn scan(&self, now: f64) {
        let shells = read_shells(&self.state_dir);
        let Some(procs) = self.src.snapshot() else { return };
        let mut g = self.lock();
        let src = self.src.clone();
        let marks = self.src.clone();
        let before = g.tracker.live_shells();
        let changed = g.tracker.observe(now, &shells, &procs, &mut |pid, start| marks.marker(pid, start), &mut |pid, start| src.details(pid, start));
        g.ports = if g.tracker.orphans().is_empty() { HashMap::new() } else { self.ports() };
        let live: HashSet<Key> = g.tracker.orphans().iter().map(|t| t.key()).collect();
        g.given_up.retain(|k| live.contains(k));
        let live = g.tracker.live_shells();
        g.unsaved |= changed;
        let waited = now - g.last_save;
        if live != before || (g.unsaved && waited >= SAVE_CHANGES_S) || (!live.is_empty() && waited >= SAVE_EVERY_S) {
            let _ = atomic_write(&self.file, &g.tracker.to_saved(now).to_bytes());
            (g.last_save, g.unsaved) = (now, false);
        }
    }

    fn ports(&self) -> HashMap<u32, Vec<u16>> {
        let mut out: HashMap<u32, Vec<u16>> = HashMap::new();
        for (pid, port) in self.src.listening().unwrap_or_default() {
            out.entry(pid).or_default().push(port);
        }
        out
    }

    /// Bis zu `timeout` warten; endet vorher eine Agenten-Shell, sofort zurück.
    pub fn wait(&self, timeout: Duration) {
        let shells = self.lock().tracker.live_shells();
        if shells.is_empty() {
            std::thread::sleep(timeout);
        } else {
            self.src.wait_any_exit(&shells, timeout);
        }
    }

    /// Kopie des Merkers (Diagnose, Tests).
    pub fn tracker(&self) -> Tracker {
        self.lock().tracker.clone()
    }

    /// Alles beenden, was [`deck_core::orphans::abandoned`] jetzt nennt (blockiert je Ziel
    /// bis zum Nachweis, höchstens ein paar Sekunden). Ein gescheitertes Ziel wird nicht
    /// noch einmal versucht.
    pub fn end_abandoned(&self, now: f64) -> Vec<Ended> {
        let due: Vec<Key> = {
            let g = self.lock();
            abandoned(&g.tracker, now).into_iter().filter(|k| !g.given_up.contains(k)).collect()
        };
        let mut out = Vec::new();
        for root in due {
            let Some(ended) = self.end_root(root, now) else { continue };
            if ended.result.is_err() {
                self.lock().given_up.insert(root);
            }
            out.push(ended);
        }
        out
    }

    fn end_root(&self, root: Key, now: f64) -> Option<Ended> {
        // Frisch hinschauen: was seit dem letzten Blick unter der Wurzel gestartet ist,
        // gehört dazu, und eine inzwischen geänderte Lage zählt.
        self.scan(now);
        let (order, ports, slot, program) = {
            let g = self.lock();
            let order = kill_order(&g.tracker, root)?;
            let mut ports: Vec<u16> = order.iter().flat_map(|k| g.ports.get(&k.0).cloned().unwrap_or_default()).collect();
            ports.sort_unstable();
            ports.dedup();
            let root_proc = g.tracker.get(root)?;
            let slot = g.tracker.shell(root_proc.shell_key()).map_or_else(|| "?".to_string(), |s| s.slot.clone());
            (order, ports, slot, exe_stem(&root_proc.exe))
        };
        let mut errors = Vec::new();
        for (pid, start) in &order {
            match self.src.terminate(*pid, *start) {
                Ok(_) => {}
                Err(e) if e == ACCESS_DENIED => errors.push(format!("PID {pid}: kein Zugriff (läuft erhöht?)")),
                Err(e) => errors.push(format!("PID {pid}: {e}")),
            }
        }
        let deadline = Instant::now() + Duration::from_secs_f64(VERIFY_S);
        let (mut alive, mut busy_ports);
        loop {
            alive = order.iter().filter(|(p, s)| self.src.running(*p, *s)).map(|(p, _)| *p).collect::<Vec<_>>();
            busy_ports = self.src.listening().unwrap_or_default().into_iter().filter(|(_, port)| ports.contains(port)).collect::<Vec<_>>();
            if (alive.is_empty() && busy_ports.is_empty()) || Instant::now() >= deadline {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        self.scan(now);
        if !alive.is_empty() {
            let pids: Vec<String> = alive.iter().map(u32::to_string).collect();
            errors.push(format!("läuft noch: PID {}", pids.join(", ")));
        }
        for (pid, port) in busy_ports {
            errors.push(format!("Port noch belegt :{port} (PID {pid})"));
        }
        let result = if errors.is_empty() { Ok(()) } else { Err(errors.join("; ")) };
        Some(Ended { slot, program, pids: order.iter().map(|k| k.0).collect(), ports, result })
    }
}

#[cfg(test)]
#[path = "orphans_tests.rs"]
mod tests;
