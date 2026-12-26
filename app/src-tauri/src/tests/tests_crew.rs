//! Arbeiter beim Umzug ihres Chats auf den Server (`crew.rs`).

use std::fs;

use deck_core::remote::proto::{ServerWorker, ToDeck};
use deck_core::worker::args::Spec;
use deck_core::worker::record::{Owner, Phase, Proc, WorkerRecord};
use deck_services::worker::files::write_record;
use deck_services::worker::places::Places;
use deck_services::worker::watch::WorkerWatch;
use serde_json::{Value, json};

use crate::tests_accounts::{killed, launches, shell_at};
use crate::tests_server_world::*;
use crate::tests_to_server::{laptop, packed};

const HALF_HOUR: f64 = 1800.0;

fn places(w: &World) -> Places {
    Places::under(&w.r.deck.paths.app_dir)
}

fn put(w: &mut World, name: &str, phase: Phase, parked: bool) {
    let places = places(w);
    let owner = Owner { session: Some(SID.into()), shell: None };
    let rec = WorkerRecord { name: name.into(), phase, parked, owner, supervisor: Some(Proc { pid: 1, started: 1 }), cwd: "C:/arbeit".into(), ..Default::default() };
    write_record(&places, &rec).unwrap();
    let spec = Spec { name: name.into(), cwd: "C:/arbeit".into(), prompt: "Auftrag".into(), ..Spec::default() };
    deck_core::paths::save_json(&places.spec(name), &serde_json::to_value(spec).unwrap()).unwrap();
    w.r.deck.quiet.workers = WorkerWatch::new(places, |_| true);
}

fn order(w: &World, name: &str) -> Option<Value> {
    deck_core::paths::load_json(&places(w).park(name))
}

fn is_gone(w: &World, name: &str) -> bool {
    order(w, name).is_some_and(|o| o["gone"] == true)
}

/// Ein ruhender Chat, dessen Arbeiter `w1` nach einer halben Stunde noch läuft und dann stillhält.
fn held(more: &[&str]) -> World {
    let mut w = laptop("idle");
    for n in ["w1"].iter().chain(more) {
        put(&mut w, n, Phase::Running, false);
    }
    w.r.deck.move_to_server("B4", false, T0 + 1.0);
    w.r.deck.tick(T0 + HALF_HOUR);
    assert!(order(&w, "w1").is_none() && w.received().is_empty(), "eine halbe Stunde dürfen sie fertig werden");
    w.r.deck.tick(T0 + HALF_HOUR + 2.0);
    assert!(order(&w, "w1").unwrap()["until"].is_number() && w.received().is_empty(), "erst halten sie an");
    for n in ["w1"].iter().chain(more) {
        put(&mut w, n, Phase::Waiting, true);
    }
    w
}

fn opened(w: &mut World, at: f64) {
    w.r.procs.alive.lock().unwrap().clear();
    shell_at(&w.r, "B4", 41, at);
    w.r.deck.tick(at + 1.0);
    assert!(w.r.deck.acc.moves.is_empty());
}

#[test]
fn a_worker_that_finishes_in_time_does_not_move() {
    let mut w = laptop("idle");
    put(&mut w, "w1", Phase::Running, false);
    w.r.deck.move_to_server("B4", false, T0 + 1.0);
    w.r.deck.tick(T0 + 900.0);
    put(&mut w, "w1", Phase::Done, false);
    packed(&mut w, T0 + 902.0);
    assert!(order(&w, "w1").is_none());
    assert!(!w.spec().args.iter().any(|a| a.contains("Agent Deck")), "kein Anstoß");
}

#[test]
fn after_half_an_hour_the_rest_comes_along_and_ends_here_once_the_server_has_it() {
    let mut w = held(&["w2"]);
    w.takes_crew(&["w1"]);
    let at = T0 + HALF_HOUR + 4.0;
    packed(&mut w, at);
    let sent = String::from_utf8_lossy(&w.received()[0]).into_owned();
    assert!(sent.contains(r#""name":"w1""#) && sent.contains(r#""name":"w2""#));
    assert!(w.spec().args.last().unwrap().contains("deck-worker wait"), "{:?}", w.spec().args);
    assert!(order(&w, "w1").unwrap()["until"].is_null(), "wartet auf den Server");
    assert!(order(&w, "w2").is_none(), "der Server nahm ihn nicht, er arbeitet hier weiter");
    opened(&mut w, at + 2.0);
    assert!(!is_gone(&w, "w1"));
    w.say(ToDeck::Workers { all: vec![ServerWorker { name: "w1".into(), phase: Phase::Running, owner: Owner::default() }] });
    until("beendet", || {
        w.r.deck.tick(at + 6.0);
        is_gone(&w, "w1")
    });
}

#[test]
fn a_worker_that_waits_for_an_account_is_not_waited_for() {
    let mut w = laptop("idle");
    put(&mut w, "w1", Phase::Waiting, false);
    w.r.deck.move_to_server("B4", false, T0 + 1.0);
    w.r.deck.tick(T0 + 2.0);
    assert!(order(&w, "w1").is_some());
}

#[test]
fn a_worker_that_does_not_listen_stays_here() {
    let mut w = held(&[]);
    put(&mut w, "w1", Phase::Running, false);
    let at = T0 + HALF_HOUR + 330.0;
    packed(&mut w, at);
    let sent = String::from_utf8_lossy(&w.received()[0]).into_owned();
    assert!(sent.contains(r#""workers":["w1"]"#) && sent.contains(r#""crew":[]"#));
    assert!(order(&w, "w1").is_none());
}

#[test]
fn while_the_chat_answers_its_workers_carry_on() {
    let mut w = held(&[]);
    let now = T0 + HALF_HOUR + 3.0;
    w.r.state("B4", json!({"slot": "B4", "status": "thinking", "ts": now, "session_id": SID}));
    w.r.deck.tick(now + 1.0);
    assert!(order(&w, "w1").is_none() && w.received().is_empty());
}

#[test]
fn called_off_or_failed_everyone_goes_on_here() {
    let mut w = held(&[]);
    w.r.deck.stay_on_laptop("B4");
    assert!(order(&w, "w1").is_none());

    let mut w = held(&[]);
    w.takes_nothing();
    packed(&mut w, T0 + HALF_HOUR + 4.0);
    assert!(order(&w, "w1").is_none() && launches(&w.r).is_empty());

    let mut w = held(&[]);
    w.takes_crew(&["w1"]);
    w.r.procs.refuse_kill.store(true, std::sync::atomic::Ordering::SeqCst);
    let at = T0 + HALF_HOUR + 4.0;
    packed(&mut w, at);
    until("zurück", || {
        w.r.deck.tick(at + 1.0);
        w.r.deck.acc.moves.is_empty()
    });
    assert!(order(&w, "w1").is_none());
}

#[test]
fn at_once_they_come_along_without_the_half_hour() {
    let mut w = laptop("thinking");
    put(&mut w, "w1", Phase::Running, false);
    w.takes_crew(&["w1"]);
    w.r.deck.move_to_server("B4", true, T0 + 1.0);
    w.r.deck.tick(T0 + 4.0);
    assert!(order(&w, "w1").is_some() && w.received().is_empty());
    put(&mut w, "w1", Phase::Waiting, true);
    packed(&mut w, T0 + 6.0);
    assert_eq!(killed(&w.r), [40]);
    assert!(order(&w, "w1").unwrap()["until"].is_null());
}

#[test]
fn after_a_restart_of_the_deck_it_still_ends_who_the_server_has() {
    let mut w = laptop("idle");
    put(&mut w, "w1", Phase::Waiting, true);
    fs::write(places(&w).park("w1"), json!({"hard_at": 0.0, "until": null, "gone": false}).to_string()).unwrap();
    w.r.deck.remote.crew = Default::default();
    w.say(ToDeck::Workers { all: vec![ServerWorker { name: "w1".into(), phase: Phase::Running, owner: Owner::default() }] });
    until("beendet", || {
        w.r.deck.tick(T0 + 3.0);
        is_gone(&w, "w1")
    });
}
