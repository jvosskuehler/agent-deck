//! Der Aufseher gegen Attrappen: claude, Junctions, Konten und Uhr sind gespielt.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use deck_core::account_choice::Standing;
use deck_core::claude::usage_live::Live;
use deck_core::worker::args::Spec;
use deck_core::worker::limits::Limits;
use deck_core::worker::record::{Phase, Proc};

use super::files::read_record;
use super::places::Places;
use super::supervise::{World, supervise};
use super::sys::{AccountInfo, ClaudeProc, Clock, Launcher, Ledger, Line, Links};

pub(super) const T0: f64 = 1_797_600_000.0;

#[derive(Default)]
pub(super) struct FakeLinks {
    target: RefCell<Option<PathBuf>>,
    calls: RefCell<Vec<String>>,
}

impl Links for FakeLinks {
    fn create(&self, _: &Path, target: &Path) -> io::Result<()> {
        self.calls.borrow_mut().push(format!("create {}", target.display()));
        *self.target.borrow_mut() = Some(target.into());
        Ok(())
    }
    fn retarget(&self, _: &Path, target: &Path) -> io::Result<()> {
        self.calls.borrow_mut().push(format!("retarget {}", target.display()));
        *self.target.borrow_mut() = Some(target.into());
        Ok(())
    }
    fn target(&self, _: &Path) -> Option<PathBuf> {
        self.target.borrow().clone()
    }
    fn remove(&self, _: &Path) -> io::Result<bool> {
        self.calls.borrow_mut().push("remove".into());
        Ok(self.target.borrow_mut().take().is_some())
    }
}

/// Je Start ein Drehbuch: diese Zeilen, danach ist stdout zu (Ende oder Absturz).
pub(super) struct FakeLauncher {
    runs: RefCell<VecDeque<Vec<String>>>,
    pub(super) args: RefCell<Vec<Vec<String>>>,
    pub(super) sent: Rc<RefCell<Vec<String>>>,
}

struct FakeProc {
    lines: VecDeque<String>,
    sent: Rc<RefCell<Vec<String>>>,
}

impl ClaudeProc for FakeProc {
    fn proc(&self) -> Proc {
        Proc { pid: 42, started: 1 }
    }
    fn send(&mut self, line: &str) -> io::Result<()> {
        self.sent.borrow_mut().push(line.into());
        Ok(())
    }
    fn close_stdin(&mut self) {
        self.sent.borrow_mut().push("<close>".into());
    }
    fn next_line(&mut self, _: Duration) -> Line {
        self.lines.pop_front().map_or(Line::Closed, Line::Text)
    }
    fn wait_exit(&mut self) -> Option<i32> {
        Some(0)
    }
}

impl Launcher for FakeLauncher {
    fn spawn(&self, args: &[String], _: &Path, _: &Path) -> io::Result<Box<dyn ClaudeProc>> {
        self.args.borrow_mut().push(args.to_vec());
        let lines = self.runs.borrow_mut().pop_front().unwrap_or_default();
        Ok(Box::new(FakeProc { lines: lines.into(), sent: self.sent.clone() }))
    }
}

pub(super) struct FakeLedger {
    pub(super) accounts: RefCell<Vec<AccountInfo>>,
    live: RefCell<Vec<(String, i64)>>,
}

impl Ledger for FakeLedger {
    fn accounts(&self, _: f64) -> Vec<AccountInfo> {
        self.accounts.borrow().clone()
    }
    fn limits(&self) -> Limits {
        Limits::default()
    }
    fn write_live(&self, account: &str, live: Live) {
        let pct = live.session.map_or(0, |w| w.percent);
        self.live.borrow_mut().push((account.into(), pct));
        if let Some(a) = self.accounts.borrow_mut().iter_mut().find(|a| a.id == account) {
            a.standing.session = Some(pct);
        }
    }
}

pub(super) struct FakeClock {
    now: Cell<f64>,
    pub(super) slept: RefCell<Vec<f64>>,
}

impl Clock for FakeClock {
    fn now(&self) -> f64 {
        self.now.set(self.now.get() + 1.0);
        self.now.get()
    }
    fn sleep(&self, secs: f64) {
        self.slept.borrow_mut().push(secs);
        self.now.set(self.now.get() + secs);
    }
}

pub(super) fn account(id: &str, session: i64, week_end_h: i64) -> AccountInfo {
    AccountInfo {
        id: id.into(),
        dir: PathBuf::from(format!("C:\\konten\\{id}")),
        signed_in: true,
        standing: Standing { session: Some(session), week: Some(10), week_resets_at: Some(T0 as i64 + week_end_h * 3600) },
        resets: vec![T0 + 600.0],
        models: Default::default(),
    }
}

pub(super) const INIT: &str = r#"{"type":"system","subtype":"init","session_id":"s1"}"#;
pub(super) const OK: &str = r#"{"type":"result","subtype":"success","is_error":false,"result":"Ergebnis A"}"#;

fn rate(pct: f64) -> String {
    rate_until(pct, 1_797_640_800)
}

fn rate_until(pct: f64, reset: i64) -> String {
    format!(r#"{{"type":"rate_limit_event","rate_limit_info":{{"unifiedWindows":{{"five_hour":{{"utilization":{pct},"resetsAt":{reset}}}}}}}}}"#)
}

pub(super) struct Rig {
    _tmp: tempfile::TempDir,
    pub(super) places: Places,
    pub(super) links: FakeLinks,
    pub(super) launcher: FakeLauncher,
    pub(super) ledger: FakeLedger,
    pub(super) clock: FakeClock,
}

pub(super) fn rig(runs: Vec<Vec<&str>>, accounts: Vec<AccountInfo>) -> Rig {
    let tmp = tempfile::tempdir().unwrap();
    Rig {
        places: Places::under(tmp.path()),
        _tmp: tmp,
        links: FakeLinks::default(),
        launcher: FakeLauncher {
            runs: RefCell::new(runs.into_iter().map(|r| r.into_iter().map(String::from).collect()).collect()),
            args: RefCell::default(),
            sent: Rc::default(),
        },
        ledger: FakeLedger { accounts: RefCell::new(accounts), live: RefCell::default() },
        clock: FakeClock { now: Cell::new(T0), slept: RefCell::default() },
    }
}

impl Rig {
    fn run(&self, account: Option<&str>) -> Phase {
        let world = World { places: &self.places, links: &self.links, launcher: &self.launcher, ledger: &self.ledger, clock: &self.clock, alive: &|_| true, kill: &|_| Ok(()) };
        let spec = Spec { name: "w1".into(), cwd: "C:\\arbeit".into(), prompt: "Auftrag".into(), account: account.map(String::from), ..Spec::default() };
        supervise(&world, &spec, Proc { pid: 7, started: 1 })
    }
}

#[test]
fn a_clean_run_ends_done_with_the_result_file_and_no_slot_left() {
    let r = rig(vec![vec![INIT, OK]], vec![account("main", 10, 50), account("a2", 10, 20)]);
    assert_eq!(r.run(None), Phase::Done);
    let rec = read_record(&r.places, "w1").unwrap();
    assert_eq!((rec.phase, rec.account.as_str(), rec.session_id.as_deref(), rec.restarts), (Phase::Done, "a2", Some("s1"), 0));
    assert_eq!(std::fs::read_to_string(r.places.result("w1")).unwrap(), "Ergebnis A");
    assert_eq!(r.links.calls.borrow().as_slice(), ["create C:\\konten\\a2", "remove"]);
    assert_eq!(r.launcher.sent.borrow().last().map(String::as_str), Some("<close>"));
    let log = std::fs::read_to_string(r.places.events("w1")).unwrap();
    assert!(!log.contains("Auftrag") && !log.contains("Ergebnis A"), "kein Text im Protokoll");
}

#[test]
fn a_crash_resumes_the_session_and_the_result_still_arrives() {
    let r = rig(vec![vec![INIT, r#"{"type":"assistant"}"#], vec![INIT, OK]], vec![account("main", 10, 50)]);
    assert_eq!(r.run(None), Phase::Done);
    let args = r.launcher.args.borrow();
    assert!(!args[0].contains(&"--resume".to_string()));
    assert!(args[1].windows(2).any(|w| w == ["--resume", "s1"]));
    assert_eq!(read_record(&r.places, "w1").unwrap().restarts, 1);
}

#[test]
fn after_three_restarts_in_ten_minutes_the_worker_fails() {
    let r = rig(vec![vec![INIT]; 5], vec![account("main", 10, 50)]);
    assert_eq!(r.run(None), Phase::Failed);
    let rec = read_record(&r.places, "w1").unwrap();
    assert_eq!((rec.restarts, r.launcher.args.borrow().len()), (3, 4));
    assert!(rec.error.unwrap().contains("Neustarts"));
}

#[test]
fn a_busy_account_reported_by_claude_is_left_by_retargeting_the_slot() {
    let lines = vec![INIT, &*Box::leak(rate(0.93).into_boxed_str()), OK];
    let r = rig(vec![lines], vec![account("main", 10, 50), account("a2", 10, 100)]);
    assert_eq!(r.run(Some("main")), Phase::Done);
    assert_eq!(r.ledger.live.borrow().as_slice(), [("main".to_string(), 93)]);
    assert_eq!(r.links.calls.borrow().as_slice(), ["create C:\\konten\\main", "retarget C:\\konten\\a2", "remove"]);
    let rec = read_record(&r.places, "w1").unwrap();
    assert_eq!((rec.account.as_str(), rec.switches, r.launcher.args.borrow().len()), ("a2", 1, 1));
}

#[test]
fn an_answer_still_from_the_left_account_is_not_counted_for_the_new_one() {
    let lines: Vec<&str> = [INIT.to_string(), rate(0.93), rate(0.95), rate_until(0.05, 1_797_643_200), OK.to_string()].into_iter().map(|l| &*Box::leak(l.into_boxed_str())).collect();
    let r = rig(vec![lines], vec![account("main", 10, 50), account("a2", 10, 100)]);
    assert_eq!(r.run(Some("main")), Phase::Done);
    assert_eq!(r.ledger.live.borrow().as_slice(), [("main".to_string(), 93), ("a2".to_string(), 5)]);
    assert_eq!(read_record(&r.places, "w1").unwrap().switches, 1);
}

#[test]
fn with_no_account_left_the_worker_waits_for_the_reset_and_then_starts() {
    let r = rig(vec![vec![INIT, OK]], vec![account("main", 95, 50)]);
    let world_clock = WakeClock { inner: &r.clock, accounts: &r.ledger.accounts };
    let world = World { places: &r.places, links: &r.links, launcher: &r.launcher, ledger: &r.ledger, clock: &world_clock, alive: &|_| true, kill: &|_| Ok(()) };
    let spec = Spec { name: "w1".into(), cwd: "C:\\arbeit".into(), prompt: "Auftrag".into(), ..Spec::default() };
    assert_eq!(supervise(&world, &spec, Proc { pid: 7, started: 1 }), Phase::Done);
    assert!((60.0..=1800.0).contains(&r.clock.slept.borrow().iter().sum::<f64>()));
}

/// Nach dem ersten Schlaf haben alle Konten wieder Luft.
struct WakeClock<'a> {
    inner: &'a FakeClock,
    accounts: &'a RefCell<Vec<AccountInfo>>,
}

impl Clock for WakeClock<'_> {
    fn now(&self) -> f64 {
        self.inner.now()
    }
    fn sleep(&self, secs: f64) {
        self.inner.sleep(secs);
        for a in self.accounts.borrow_mut().iter_mut() {
            a.standing.session = Some(0);
        }
    }
}

#[test]
fn a_pinned_account_that_is_not_signed_in_fails_without_starting_claude() {
    let mut off = account("a2", 10, 20);
    off.signed_in = false;
    let r = rig(vec![vec![INIT, OK]], vec![account("main", 10, 50), off]);
    assert_eq!(r.run(Some("a2")), Phase::Failed);
    assert!(r.launcher.args.borrow().is_empty());
}

#[test]
fn a_resumed_worker_no_longer_insists_on_the_account_it_was_started_with() {
    let r = rig(vec![vec![INIT, OK]], vec![account("main", 95, 50), account("a2", 10, 100)]);
    let world = World { places: &r.places, links: &r.links, launcher: &r.launcher, ledger: &r.ledger, clock: &r.clock, alive: &|_| true, kill: &|_| Ok(()) };
    let spec = Spec { name: "w1".into(), cwd: "C:\\arbeit".into(), account: Some("main".into()), resume: Some("s1".into()), ..Spec::default() };
    assert_eq!(supervise(&world, &spec, Proc { pid: 7, started: 1 }), Phase::Done);
    assert_eq!(read_record(&r.places, "w1").unwrap().account, "a2");
}

#[test]
fn a_manual_switch_request_is_carried_out_between_lines() {
    let r = rig(vec![vec![INIT, r#"{"type":"assistant"}"#, OK]], vec![account("main", 10, 50), account("uke", 10, 100)]);
    deck_core::paths::save_json(&r.places.switch_request("w1"), &serde_json::json!({"to": "uke"})).unwrap();
    assert_eq!(r.run(Some("main")), Phase::Done);
    assert!(r.links.calls.borrow().contains(&"retarget C:\\konten\\uke".to_string()));
    assert!(!r.places.switch_request("w1").exists());
}

#[test]
fn a_worker_with_a_model_starts_on_an_account_with_room_for_that_model() {
    let full_model = |mut a: AccountInfo| {
        a.models = deck_core::model_limit::ModelLimits { limits: vec![("Fable".into(), Some(99))], hits: Vec::new() };
        a
    };
    let r = rig(vec![vec![INIT, OK]], vec![account("main", 10, 50), full_model(account("a2", 10, 20))]);
    let world = World { places: &r.places, links: &r.links, launcher: &r.launcher, ledger: &r.ledger, clock: &r.clock, alive: &|_| true, kill: &|_| Ok(()) };
    let spec = Spec { name: "w1".into(), cwd: "C:\\arbeit".into(), prompt: "Auftrag".into(), model: Some("fable".into()), ..Spec::default() };
    assert_eq!(supervise(&world, &spec, Proc { pid: 7, started: 1 }), Phase::Done);
    assert_eq!(read_record(&r.places, "w1").unwrap().account, "main", "a2 hätte die frühere Woche, aber kein Fable mehr");
}

const BG1: &str = r#"{"type":"system","subtype":"background_tasks_changed","tasks":[{"task_id":"a"}]}"#;
const BG0: &str = r#"{"type":"system","subtype":"background_tasks_changed","tasks":[]}"#;
const EMPTY: &str = r#"{"type":"result","subtype":"success","is_error":false,"result":""}"#;

#[test]
fn an_empty_success_after_the_subagents_died_at_the_limit_resumes_the_same_session() {
    let full = &*Box::leak(rate(1.03).into_boxed_str());
    let tasks = r#"{"type":"system","subtype":"task_notification","task_id":"a","status":"failed"}"#;
    let r = rig(vec![vec![INIT, BG1, full, tasks, BG0, EMPTY], vec![INIT, OK]], vec![account("main", 10, 50)]);
    let clock = WakeClock { inner: &r.clock, accounts: &r.ledger.accounts };
    let world = World { places: &r.places, links: &r.links, launcher: &r.launcher, ledger: &r.ledger, clock: &clock, alive: &|_| true, kill: &|_| Ok(()) };
    let spec = Spec { name: "w1".into(), cwd: "C:\\arbeit".into(), prompt: "Auftrag".into(), ..Spec::default() };
    assert_eq!(supervise(&world, &spec, Proc { pid: 7, started: 1 }), Phase::Done);
    assert!(r.clock.slept.borrow().iter().sum::<f64>() >= 60.0, "am vollen Konto auf den Reset gewartet");
    let args = r.launcher.args.borrow();
    assert_eq!(args.len(), 2, "nicht nach dem leeren Ergebnis aufhören");
    assert!(args[1].windows(2).any(|w| w == ["--resume", "s1"]));
}

#[test]
fn a_due_worker_without_a_target_starts_no_new_turn_and_waits_for_the_reset() {
    let busy = &*Box::leak(rate(0.92).into_boxed_str());
    let r = rig(vec![vec![INIT, BG1, busy, OK], vec![INIT, OK]], vec![account("main", 10, 50)]);
    let clock = WakeClock { inner: &r.clock, accounts: &r.ledger.accounts };
    let spec = Spec { name: "w1".into(), cwd: "C:\\arbeit".into(), prompt: "Auftrag".into(), ..Spec::default() };
    let world = World { places: &r.places, links: &r.links, launcher: &r.launcher, ledger: &r.ledger, clock: &clock, alive: &|_| true, kill: &|_| Ok(()) };
    assert_eq!(supervise(&world, &spec, Proc { pid: 7, started: 1 }), Phase::Done);
    let closes = r.launcher.sent.borrow().iter().filter(|s| *s == "<close>").count();
    assert_eq!(closes, 2, "nach der laufenden Antwort stdin zu, obwohl ein Unteragent noch lief");
    assert!(r.clock.slept.borrow().iter().sum::<f64>() >= 60.0, "auf den Reset gewartet");
    assert!(r.launcher.args.borrow()[1].windows(2).any(|w| w == ["--resume", "s1"]));
    assert!(std::fs::read_to_string(r.places.events("w1")).unwrap().contains("\"hold\""));
}

