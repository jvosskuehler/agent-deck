//! Die Befehle gegen Attrappen: Prozesse und Junctions sind gespielt.

use std::cell::{Cell, RefCell};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use deck_core::worker::args::{LimitChange, Spec};
use deck_core::worker::limits::WeekLimit;
use deck_core::worker::record::{Owner, Phase, Proc, WorkerRecord};

use super::control::{Control, Procs};
use super::files::{read_record, write_record};
use super::places::Places;
use super::sys::{Clock, Links};

#[derive(Default)]
struct FakeProcs {
    alive: RefCell<Vec<Proc>>,
    killed: RefCell<Vec<u32>>,
    spawned: Cell<u32>,
}

impl Procs for FakeProcs {
    fn alive(&self, p: Proc) -> bool {
        self.alive.borrow().contains(&p)
    }
    fn kill(&self, p: Proc) -> io::Result<()> {
        self.killed.borrow_mut().push(p.pid);
        self.alive.borrow_mut().retain(|a| *a != p);
        Ok(())
    }
    fn spawn_supervisor(&self, _: &str) -> io::Result<Proc> {
        let p = Proc { pid: 900 + self.spawned.replace(self.spawned.get() + 1), started: 5 };
        self.alive.borrow_mut().push(p);
        Ok(p)
    }
}

#[derive(Default)]
struct FakeLinks {
    removed: RefCell<Vec<PathBuf>>,
}

impl Links for FakeLinks {
    fn create(&self, _: &Path, _: &Path) -> io::Result<()> {
        Ok(())
    }
    fn retarget(&self, _: &Path, _: &Path) -> io::Result<()> {
        Ok(())
    }
    fn target(&self, _: &Path) -> Option<PathBuf> {
        None
    }
    fn remove(&self, link: &Path) -> io::Result<bool> {
        self.removed.borrow_mut().push(link.into());
        Ok(true)
    }
}

struct Ticks(Cell<f64>);

impl Clock for Ticks {
    fn now(&self) -> f64 {
        self.0.get()
    }
    fn sleep(&self, secs: f64) {
        self.0.set(self.0.get() + secs);
    }
}

const SUP: Proc = Proc { pid: 10, started: 1 };
const CLAUDE: Proc = Proc { pid: 11, started: 2 };

fn record(name: &str, phase: Phase) -> WorkerRecord {
    WorkerRecord { name: name.into(), phase, supervisor: Some(SUP), claude: Some(CLAUDE), account: "a2".into(), ..WorkerRecord::default() }
}

fn with<R>(f: impl FnOnce(&Control, &Places, &FakeProcs, &FakeLinks) -> R) -> R {
    let tmp = tempfile::tempdir().unwrap();
    let places = Places::under(tmp.path());
    let (procs, links, clock) = (FakeProcs::default(), FakeLinks::default(), Ticks(Cell::new(1000.0)));
    let control = Control { places: &places, procs: &procs, links: &links, clock: &clock };
    f(&control, &places, &procs, &links)
}

#[test]
fn stop_kills_the_supervisor_before_claude_and_cleans_the_slot() {
    with(|c, places, procs, links| {
        write_record(places, &record("w1", Phase::Running)).unwrap();
        procs.alive.borrow_mut().extend([SUP, CLAUDE]);
        assert_eq!(c.stop("w1").0, 0);
        assert_eq!(procs.killed.borrow().as_slice(), [10, 11]);
        assert_eq!(links.removed.borrow().as_slice(), [places.slot("w1")]);
        assert_eq!(read_record(places, "w1").unwrap().phase, Phase::Stopped);
    });
}

#[test]
fn stop_never_touches_a_pid_whose_start_time_differs() {
    with(|c, places, procs, _| {
        write_record(places, &record("w1", Phase::Running)).unwrap();
        procs.alive.borrow_mut().push(Proc { pid: 10, started: 99 });
        assert_eq!(c.stop("w1").0, 0);
        assert!(procs.killed.borrow().is_empty(), "die PID gehört inzwischen einem anderen Prozess");
    });
}

#[test]
fn list_marks_a_worker_with_a_dead_supervisor_failed_and_removes_stray_slots() {
    with(|c, places, procs, links| {
        write_record(places, &record("tot", Phase::Running)).unwrap();
        procs.alive.borrow_mut().push(CLAUDE);
        let mut alive = record("lebt", Phase::Running);
        alive.supervisor = Some(Proc { pid: 20, started: 3 });
        write_record(places, &alive).unwrap();
        procs.alive.borrow_mut().push(Proc { pid: 20, started: 3 });
        for slot in ["tot", "lebt", "fremd"] {
            fs::create_dir_all(places.slot(slot)).unwrap();
        }
        let (code, out) = c.list(false);
        assert_eq!(code, 0);
        assert!(out.contains("tot") && out.contains("failed") && out.contains("running"));
        let removed = links.removed.borrow();
        assert!(removed.contains(&places.slot("tot")) && removed.contains(&places.slot("fremd")));
        assert!(!removed.contains(&places.slot("lebt")), "der Slot eines lebenden Arbeiters bleibt");
        assert_eq!(read_record(places, "tot").unwrap().error.as_deref(), Some("Aufseher lebt nicht mehr"));
        assert_eq!(procs.killed.borrow().as_slice(), [11], "das claude ohne Aufseher endet vor dem Aufräumen");
    });
}

#[test]
fn wait_returns_the_result_and_the_exit_code_of_the_phase_or_gives_up_after_the_timeout() {
    with(|c, places, procs, _| {
        write_record(places, &record("fertig", Phase::Done)).unwrap();
        fs::write(places.result("fertig"), "Antwort").unwrap();
        assert_eq!(c.wait("fertig", None), (0, "Antwort".to_string()));
        write_record(places, &record("laeuft", Phase::Running)).unwrap();
        procs.alive.borrow_mut().push(SUP);
        assert_eq!(c.wait("laeuft", Some(3.0)).0, 124);
        procs.alive.borrow_mut().clear();
        assert_eq!(c.wait("laeuft", None).0, 1, "Aufseher tot = gescheitert");
    });
}

#[test]
fn a_running_worker_cannot_be_started_twice() {
    with(|c, places, procs, _| {
        let cwd = places.workers.parent().unwrap().to_path_buf();
        let spec = Spec { name: "w1".into(), cwd: cwd.to_string_lossy().into(), ..Spec::default() };
        assert!(c.start(spec.clone(), "Auftrag".into()).is_ok());
        assert_eq!(read_record(places, "w1").unwrap().supervisor, Some(Proc { pid: 900, started: 5 }));
        assert!(c.start(spec, "Auftrag".into()).is_err());
        assert_eq!(procs.alive.borrow().len(), 1);
    });
}

fn start(c: &Control, places: &Places, name: &str) {
    let cwd = places.workers.parent().unwrap().to_string_lossy().into_owned();
    c.start(Spec { name: name.into(), cwd, model: Some("opus".into()), ..Spec::default() }, "Auftrag".into()).unwrap();
}

fn spec_on_disk(places: &Places, name: &str) -> Spec {
    serde_json::from_value(deck_core::paths::load_json(&places.spec(name)).unwrap()).unwrap()
}

#[test]
fn a_stopped_worker_resumes_its_session_with_its_old_order() {
    with(|c, places, _, _| {
        start(c, places, "w1");
        let mut rec = read_record(places, "w1").unwrap();
        rec.session_id = Some("s1".into());
        write_record(places, &rec).unwrap();
        assert!(c.resume("w1", &Owner::default()).is_err(), "er läuft noch");
        assert_eq!(c.stop("w1").0, 0);
        c.resume("w1", &Owner::default()).unwrap();
        let spec = spec_on_disk(places, "w1");
        assert_eq!((spec.resume.as_deref(), spec.prompt.as_str(), spec.model.as_deref()), (Some("s1"), "Auftrag", Some("opus")));
        assert_eq!(read_record(places, "w1").unwrap().phase, Phase::Queued);
    });
}

#[test]
fn a_worker_belongs_to_the_chat_that_started_it_until_another_chat_resumes_it() {
    with(|c, places, _, _| {
        let chat = |s: &str| Owner { session: Some(s.into()), shell: Some(format!("{s}-fenster")) };
        let cwd = places.workers.parent().unwrap().to_string_lossy().into_owned();
        c.start(Spec { name: "w1".into(), cwd, owner: chat("a"), ..Spec::default() }, "Auftrag".into()).unwrap();
        let owner = || read_record(places, "w1").unwrap().owner;
        assert_eq!(owner(), chat("a"));
        c.stop("w1");
        c.resume("w1", &Owner::default()).unwrap();
        assert_eq!(owner(), chat("a"), "von Hand oder vom Deck fortgesetzt: er bleibt beim alten Chat");
        c.stop("w1");
        c.resume("w1", &chat("b")).unwrap();
        assert_eq!(owner(), chat("b"));
    });
}

#[test]
fn only_workers_that_lost_their_supervisor_resume_together() {
    with(|c, places, procs, _| {
        start(c, places, "gestoppt");
        c.stop("gestoppt");
        start(c, places, "verloren");
        procs.alive.borrow_mut().clear();
        assert_eq!(c.resume_lost(), (0, "verloren: fortgesetzt".into()));
        assert_eq!(read_record(places, "gestoppt").unwrap().phase, Phase::Stopped);
        assert_eq!(c.resume_lost(), (0, "kein verlorener Arbeiter".into()));
    });
}

#[test]
fn a_finished_worker_and_one_without_its_order_do_not_resume() {
    with(|c, places, _, _| {
        write_record(places, &record("fertig", Phase::Done)).unwrap();
        write_record(places, &record("alt", Phase::Stopped)).unwrap();
        assert!(c.resume("fertig", &Owner::default()).is_err() && c.resume("alt", &Owner::default()).is_err() && c.resume("fremd", &Owner::default()).is_err());
    });
}

#[test]
fn limits_take_over_the_old_setting_and_drop_what_has_expired() {
    with(|c, places, _, _| {
        let old = serde_json::json!({"worker_week_limit": {"main": 98}});
        let old = old.as_object().unwrap();
        let week = |id: &str, percent, until| LimitChange { week: Some((id.into(), WeekLimit { percent, until })), ..LimitChange::default() };
        assert_eq!(c.limit(LimitChange::default(), old).0, 0);
        assert!(!places.limits.exists(), "Ansehen schreibt nichts");
        c.limit(LimitChange { max_workers: Some(20), ..LimitChange::default() }, old);
        assert!(deck_core::paths::load_json(&places.limits).unwrap().get("week").is_none(), "wer nur die Anzahl ändert, friert die alten Wochengrenzen nicht ein");
        c.limit(week("weg", 0, Some(999.0)), old);
        c.limit(week("uke", 0, Some(2000.0)), old);
        let out = c.limit(LimitChange { max_workers: Some(5), ..LimitChange::default() }, old).1;
        assert!(out.contains("zugleich 5") && out.contains("main: Woche 98 %") && out.contains("uke: Woche 0 % bis 1970-01-01 00:33:20Z"), "{out}");
        assert!(!out.contains("weg:"), "{out}");
    });
}

#[test]
fn send_and_switch_only_reach_a_running_worker() {
    with(|c, places, procs, _| {
        write_record(places, &record("w1", Phase::Done)).unwrap();
        assert_eq!(c.send("w1", "mehr").0, 1);
        write_record(places, &record("w2", Phase::Running)).unwrap();
        procs.alive.borrow_mut().push(SUP);
        assert_eq!(c.send("w2", "mehr").0, 0);
        assert_eq!(fs::read_dir(places.inbox("w2")).unwrap().count(), 1);
        assert_eq!(c.switch("w2", None).0, 1, "niemand nimmt den Auftrag an: kein Wechsel");
    });
}
