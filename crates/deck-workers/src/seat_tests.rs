//! Mehrere Arbeiter: Platz, Reihenfolge und Verteilung über die Zustandsdateien der anderen.

use deck_core::worker::args::Spec;
use deck_core::worker::record::{Phase, Proc, WorkerRecord};

use super::files::{read_record, write_record};
use super::supervise::{World, supervise};
use super::supervise_tests::{INIT, OK, Rig, T0, account, rig};
use super::sys::Clock;

const LIVE: Proc = Proc { pid: 50, started: 1 };
const DEAD: Proc = Proc { pid: 51, started: 1 };

fn other(r: &Rig, name: &str, phase: Phase, account: &str, supervisor: Proc) {
    let rec = WorkerRecord { name: name.into(), phase, account: account.into(), supervisor: Some(supervisor), started_at: T0, ..WorkerRecord::default() };
    write_record(&r.places, &rec).unwrap();
}

/// Führt beim ersten Schlaf `then` aus.
struct Then<'a> {
    rig: &'a Rig,
    then: &'a dyn Fn(&Rig),
}

impl Clock for Then<'_> {
    fn now(&self) -> f64 {
        self.rig.clock.now()
    }
    fn sleep(&self, secs: f64) {
        if self.rig.clock.slept.borrow().is_empty() {
            let rec = read_record(&self.rig.places, "w1").unwrap();
            assert_eq!(rec.phase, Phase::Queued);
            (self.then)(self.rig);
        }
        self.rig.clock.sleep(secs);
    }
}

fn run(r: &Rig, spec: Spec, then: &dyn Fn(&Rig)) -> Phase {
    let clock = Then { rig: r, then };
    let world = World { places: &r.places, links: &r.links, launcher: &r.launcher, ledger: &r.ledger, clock: &clock, alive: &|p| p != DEAD, kill: &|_| Ok(()) };
    supervise(&world, &Spec { name: "w1".into(), cwd: "C:\\arbeit".into(), prompt: "Auftrag".into(), ..spec }, Proc { pid: 7, started: 1 })
}

fn two_accounts() -> Rig {
    rig(vec![vec![INIT, OK]], vec![account("frueh", 10, 20), account("spaet", 10, 50)])
}

#[test]
fn a_worker_takes_the_next_account_once_the_best_one_carries_its_share() {
    let r = two_accounts();
    for i in 0..4 {
        other(&r, &format!("o{i}"), Phase::Running, "frueh", LIVE);
    }
    assert_eq!(run(&r, Spec::default(), &|_| ()), Phase::Done);
    assert_eq!(read_record(&r.places, "w1").unwrap().account, "spaet");
}

#[test]
fn a_worker_whose_supervisor_died_neither_takes_a_seat_nor_counts_on_its_account() {
    let r = two_accounts();
    for i in 0..9 {
        other(&r, &format!("o{i}"), Phase::Running, "frueh", DEAD);
    }
    assert_eq!(run(&r, Spec::default(), &|_| ()), Phase::Done);
    assert_eq!(read_record(&r.places, "w1").unwrap().account, "frueh");
    assert!(r.clock.slept.borrow().is_empty());
}

#[test]
fn with_all_seats_taken_a_worker_queues_and_starts_when_one_ends() {
    let r = two_accounts();
    for i in 0..8 {
        other(&r, &format!("o{i}"), Phase::Running, "frueh", LIVE);
    }
    let done = run(&r, Spec::default(), &|r| {
        assert!(r.launcher.args.borrow().is_empty());
        other(r, "o3", Phase::Done, "frueh", LIVE);
    });
    assert_eq!((done, r.clock.slept.borrow().len()), (Phase::Done, 1));
}

#[test]
fn a_worker_starts_only_after_its_predecessor_is_done() {
    let r = two_accounts();
    other(&r, "erst", Phase::Running, "frueh", LIVE);
    let done = run(&r, Spec { after: vec!["erst".into()], ..Spec::default() }, &|r| {
        assert_eq!(read_record(&r.places, "w1").unwrap().queued_for.as_deref(), Some("erst"));
        other(r, "erst", Phase::Done, "frueh", LIVE);
    });
    assert_eq!(done, Phase::Done);
    assert_eq!(read_record(&r.places, "w1").unwrap().queued_for, None);
}

#[test]
fn a_resumed_worker_continues_its_session_instead_of_starting_over() {
    let r = two_accounts();
    assert_eq!(run(&r, Spec { resume: Some("s1".into()), ..Spec::default() }, &|_| ()), Phase::Done);
    assert!(r.launcher.args.borrow()[0].windows(2).any(|w| w == ["--resume", "s1"]));
}
