//! Stillhalten während eines Umzugs: wann claude endet und wie es weitergeht.

use std::cell::Cell;
use std::io;
use std::path::Path;

use deck_core::worker::args::Spec;
use deck_core::worker::record::{Phase, Proc, WorkerRecord};

use super::files::read_record;
use super::park;
use super::supervise::{World, supervise};
use super::supervise_tests::{INIT, OK, Rig, T0, account, rig};
use super::sys::{ClaudeProc, Clock, Launcher};

const CALL: &str = r#"{"type":"assistant","message":{"content":[{"type":"tool_use","name":"Bash","input":{}}]}}"#;
const RESULT: &str = r#"{"type":"user","message":{"content":[{"type":"tool_result"}]}}"#;
const HELPER_RESULT: &str = r#"{"type":"user","parent_tool_use_id":"t1","message":{"content":[{"type":"tool_result"}]}}"#;
const TEXT: &str = r#"{"type":"assistant","message":{"content":[{"type":"text"}]}}"#;
const LATE: f64 = T0 + 1e6;

/// Ruft `then` beim ersten Schlaf, in dem der Arbeiter stillhält.
struct Then<'a> {
    rig: &'a Rig,
    done: Cell<bool>,
    then: &'a dyn Fn(&Rig, &WorkerRecord),
}

impl Clock for Then<'_> {
    fn now(&self) -> f64 {
        self.rig.clock.now()
    }
    fn sleep(&self, secs: f64) {
        let rec = read_record(&self.rig.places, "w1").unwrap();
        if rec.parked && !self.done.replace(true) {
            (self.then)(self.rig, &rec);
        }
        self.rig.clock.sleep(secs);
    }
}

/// Legt den Auftrag ab, sobald claude das erste Mal startet.
struct Asked<'a>(&'a Rig, Option<(f64, Option<f64>)>);

impl Launcher for Asked<'_> {
    fn spawn(&self, args: &[String], cwd: &Path, dir: &Path) -> io::Result<Box<dyn ClaudeProc>> {
        if let (Some((hard, until)), true) = (self.1, self.0.launcher.args.borrow().is_empty()) {
            park::ask(&self.0.places, "w1", hard, until).unwrap();
        }
        self.0.launcher.spawn(args, cwd, dir)
    }
}

fn run(r: &Rig, spec: Spec, order: Option<(f64, Option<f64>)>, then: &dyn Fn(&Rig, &WorkerRecord)) -> (Phase, usize) {
    let (clock, kills) = (Then { rig: r, done: Cell::new(false), then }, Cell::new(0));
    let kill = |p: Proc| {
        assert_eq!(p.pid, 42);
        kills.set(kills.get() + 1);
        Ok(())
    };
    let world = World { places: &r.places, links: &r.links, launcher: &Asked(r, order), ledger: &r.ledger, clock: &clock, alive: &|_| true, kill: &kill };
    let phase = supervise(&world, &Spec { name: "w1".into(), cwd: "C:\\arbeit".into(), prompt: "Auftrag".into(), ..spec }, Proc { pid: 7, started: 1 });
    (phase, kills.get())
}

fn worker(lines: Vec<&str>) -> Rig {
    rig(vec![lines, vec![INIT, OK]], vec![account("main", 10, 50)])
}

#[test]
fn a_worker_stops_after_the_step_at_hand_and_goes_on_here_when_released() {
    let r = worker(vec![INIT, CALL, CALL, HELPER_RESULT, RESULT, RESULT, TEXT, OK]);
    let end = run(&r, Spec::default(), Some((LATE, None)), &|r, rec| {
        assert_eq!((rec.phase, rec.claude, rec.session_id.as_deref()), (Phase::Waiting, None, Some("s1")));
        assert_eq!(rec.last_event.as_deref(), Some("user"), "nach dem letzten Ergebnis, vor der nächsten Antwort");
        park::release(&r.places, "w1");
    });
    assert_eq!(end, (Phase::Done, 1));
    let rec = read_record(&r.places, "w1").unwrap();
    assert_eq!((rec.restarts, rec.parked), (0, false), "kein Absturz");
    assert!(r.launcher.args.borrow()[1].windows(2).any(|w| w == ["--resume", "s1"]));
}

#[test]
fn a_step_that_takes_too_long_is_cut() {
    let r = worker(vec![INIT, CALL, TEXT, TEXT]);
    assert_eq!(run(&r, Spec::default(), Some((T0, None)), &|r, _| park::release(&r.places, "w1")), (Phase::Done, 1));
}

#[test]
fn a_finished_worker_is_not_held() {
    let r = worker(vec![INIT, OK]);
    assert_eq!(run(&r, Spec::default(), Some((LATE, None)), &|_, _| panic!("er ist fertig")), (Phase::Done, 0));
    assert!(!r.places.park("w1").exists());
}

#[test]
fn once_the_server_goes_on_the_worker_ends_here_and_keeps_its_task() {
    let r = worker(vec![INIT, CALL, RESULT]);
    deck_core::paths::save_json(&r.places.spec("w1"), &serde_json::json!({})).unwrap();
    assert_eq!(run(&r, Spec::default(), Some((LATE, None)), &|r, _| park::gone(&r.places, "w1").unwrap()), (Phase::Stopped, 1));
    assert_eq!((r.launcher.args.borrow().len(), r.places.spec("w1").exists(), r.places.park("w1").exists()), (1, true, false));
}

#[test]
fn an_order_nobody_renews_ends_by_itself() {
    let r = worker(vec![INIT, CALL, RESULT]);
    assert_eq!(run(&r, Spec::default(), Some((LATE, Some(T0 + 300.0))), &|_, _| ()), (Phase::Done, 1));
}

#[test]
fn a_worker_that_waits_for_its_turn_stands_still_without_starting() {
    let r = rig(vec![vec![INIT, OK]], vec![account("main", 10, 50)]);
    park::ask(&r.places, "w1", LATE, None).unwrap();
    let end = run(&r, Spec::default(), None, &|r, _| {
        assert!(r.launcher.args.borrow().is_empty());
        park::release(&r.places, "w1");
    });
    assert_eq!(end, (Phase::Done, 0));
}

#[test]
fn news_come_first_and_only_once() {
    let r = rig(vec![vec![INIT, CALL], vec![INIT, OK]], vec![account("main", 10, 50)]);
    let spec = Spec { resume: Some("s1".into()), news: Some("Neuer Ort".into()), ..Spec::default() };
    assert_eq!(run(&r, spec, None, &|_, _| ()).0, Phase::Done);
    let sent = r.launcher.sent.borrow();
    assert!(sent[0].contains(r"Neuer Ort\n\nDie Sitzung wurde unterbrochen") && !sent[1].contains("Neuer Ort"), "{sent:?}");
}
