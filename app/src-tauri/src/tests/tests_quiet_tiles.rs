//! Ruhende Kacheln (`deck_core::quiet_tile`) im ganzen Takt, gegen Attrappen.

use deck_core::view::{DeckView, Status};
use deck_core::worker::record::{Owner, Phase, Proc, WorkerRecord};
use deck_services::worker::files::write_record;
use deck_services::worker::places::Places;
use deck_services::worker::watch::WorkerWatch;
use serde_json::json;

use crate::tests::{Rig, rig};

fn tile(v: &DeckView, slot: &str) -> (Status, String) {
    v.blocks.iter().flat_map(|b| &b.tiles).find(|t| t.slot == slot).map(|t| (t.status, t.status_label.clone())).unwrap()
}

fn with_agents(slots: &[&str]) -> Rig {
    let mut r = rig();
    r.wt_block("A", "repo");
    for (i, s) in slots.iter().enumerate() {
        r.wt_agent(s, 71 + i as u32);
    }
    r
}

fn add_worker(r: &mut Rig, name: &str, session: &str, phase: Phase) {
    let places = Places::under(&r.deck.paths.app_dir);
    let owner = Owner { session: Some(session.into()), shell: None };
    write_record(&places, &WorkerRecord { name: name.into(), phase, owner, supervisor: Some(Proc { pid: 1, started: 1 }), ..Default::default() }).unwrap();
    r.deck.quiet.workers = WorkerWatch::with_alive(places, |_| true);
}

#[test]
fn a_chat_whose_workers_or_subagents_still_run_does_not_say_idle() {
    let mut r = with_agents(&["A1", "A2", "A3", "A4"]);
    for (slot, status, subs) in [("A1", "idle", 0), ("A2", "idle", 2), ("A3", "done", 0), ("A4", "idle", 0)] {
        r.state(slot, json!({"slot": slot, "status": status, "ts": 90.0, "session_id": slot, "subagents": subs}));
    }
    add_worker(&mut r, "w1", "A1", Phase::Running);
    add_worker(&mut r, "w2", "A1", Phase::Queued);
    add_worker(&mut r, "w3", "A3", Phase::Running);
    let v = r.deck.tick(100.0);
    assert_eq!(tile(&v, "A1"), (Status::Thinking, "2 Arbeiter".into()));
    assert_eq!(tile(&v, "A2"), (Status::Thinking, "2 Subagents".into()));
    assert_eq!(tile(&v, "A3").0, Status::Done, "eine ungelesene Antwort geht vor");
    assert_eq!(tile(&v, "A4").0, Status::Idle);
}

#[test]
fn waiting_workers_are_named_without_looking_busy() {
    let mut r = with_agents(&["A1"]);
    r.state("A1", json!({"slot": "A1", "status": "idle", "ts": 90.0, "session_id": "s"}));
    add_worker(&mut r, "w1", "s", Phase::Queued);
    assert_eq!(tile(&r.deck.tick(100.0), "A1"), (Status::Idle, "1 Arbeiter wartet".into()));
}

#[test]
fn a_new_chat_that_stays_silent_asks_for_you_until_its_first_report() {
    let mut r = with_agents(&["A1"]);
    assert_eq!(tile(&r.deck.tick(5.0), "A1").0, Status::Idle, "claude startet noch");
    assert_eq!(tile(&r.deck.tick(30.0), "A1"), (Status::Waiting, "Rückfrage".into()));
    r.state("A1", json!({"slot": "A1", "status": "idle", "ts": 31.0}));
    assert_eq!(tile(&r.deck.tick(32.0), "A1").0, Status::Idle);
}

#[test]
fn a_resumed_chat_without_a_report_is_not_a_question_once_its_statusline_writes() {
    let mut r = with_agents(&["A1"]);
    std::fs::write(r.deck.paths.state_dir.join("A1.live.json"), json!({"model": "Opus"}).to_string()).unwrap();
    assert_eq!(tile(&r.deck.tick(60.0), "A1").0, Status::Idle);
}
