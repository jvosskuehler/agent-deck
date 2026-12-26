//! Ein laufender Chat zieht vom Laptop auf den Server um (`to_server.rs`).

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::Ordering;

use deck_core::accounts::MAIN;
use deck_core::remote::MODE;
use deck_core::remote::accounts::LoginState;
use deck_core::restore::Env;
use deck_core::view::Status;
use serde_json::json;

use crate::tests_accounts::{agent, killed, launches, shell_at, tile};
use crate::tests_server_world::*;
use crate::to_server::Offer;

const CWD: &str = "/home/dev/repos/tool";

fn log_file(w: &World) -> PathBuf {
    w.r.deck.paths.app_dir.join(format!("{SID}.jsonl"))
}

fn chat(w: &World, status: &str) {
    agent(&w.r, "B4", 40, status);
    fs::write(log_file(w), "{}\n").unwrap();
    w.r.state("B4", json!({"slot": "B4", "status": status, "ts": T0 - 10.0, "session_id": SID, "effort": "high", "mode": "plan", "cwd": "Z:/gibt-es-nicht", "transcript": log_file(w).to_string_lossy()}));
}

/// Ein Agent auf dem Laptop im Slot B4, der Server ist verbunden.
pub(crate) fn laptop(status: &str) -> World {
    let mut w = World::new(ALL);
    w.r.deck.store.settings.insert(MODE.into(), false.into());
    chat(&w, status);
    w.r.deck.wt.set_env("B4", Env::Windows);
    w.r.deck.tick(T0);
    w.takes_in(CWD);
    w
}

/// Ticken, bis der Server alles hat und das Deck das Ergebnis kennt.
pub(crate) fn packed(w: &mut World, at: f64) {
    let before = w.received().len();
    w.r.deck.tick(at);
    until("hingeschickt", || w.received().len() > before);
    until("Ergebnis", || {
        w.r.deck.tick(at + 0.1);
        !w.r.deck.packing("B4")
    });
}

fn label(w: &mut World, at: f64) -> String {
    tile(&w.r.deck.tick(at), "B4").status_label
}

#[test]
fn gently_it_waits_for_the_answer_and_goes_on_there_without_a_new_one() {
    let mut w = laptop("thinking");
    assert_eq!(w.r.deck.server_offer("B4"), Offer::Move);
    w.r.deck.move_to_server("B4", false, T0 + 1.0);
    assert_eq!(label(&mut w, T0 + 2.0), "Umzug wartet");
    assert!(w.received().is_empty() && w.r.typed().is_empty(), "die Antwort läuft weiter");
    assert_eq!(w.r.deck.server_offer("B4"), Offer::Cancel);

    chat(&w, "idle");
    packed(&mut w, T0 + 3.0);
    assert_eq!(killed(&w.r), [40]);
    assert_eq!(label(&mut w, T0 + 4.0), "zieht auf den Server", "das Konto wechselt er nicht");
    let s = w.spec();
    assert_eq!((s.cwd.as_str(), id(&s), &s.args[..2]), (CWD, MAIN, &["--resume".to_string(), SID.to_string()][..]));
    assert!(s.args.windows(2).any(|a| a == ["--effort", "high"]), "{:?}", s.args);
    assert!(!s.args.iter().any(|a| a.contains("Agent Deck")), "kein Anstoß, der kostet: {:?}", s.args);
    assert_eq!(w.r.deck.wt.env_of("B4"), Env::Remote);
    let sent = String::from_utf8_lossy(&w.received()[0]).into_owned();
    assert!(sent.contains("move.json") && sent.contains("session.jsonl"));

    w.r.procs.alive.lock().unwrap().clear();
    shell_at(&w.r, "B4", 41, T0 + 6.0);
    w.r.deck.tick(T0 + 7.0);
    assert!(w.r.deck.acc.moves.is_empty());
    assert_eq!(w.r.deck.server_offer("B4"), Offer::None, "er ist schon dort");
    assert!(log_file(&w).is_file(), "hier bleibt alles liegen");
}

#[test]
fn at_once_cuts_the_answer_and_nudges_the_chat_there() {
    let mut w = laptop("thinking");
    w.r.deck.move_to_server("B4", true, T0 + 1.0);
    assert_eq!(w.r.typed(), [(40, "\x1b".to_string())]);
    w.r.deck.tick(T0 + 2.0);
    assert!(w.received().is_empty(), "claude schreibt den Abbruch noch auf");
    packed(&mut w, T0 + 4.0);
    assert!(w.spec().args.last().unwrap().contains("auf den Server umgezogen"), "{:?}", w.spec().args);
}

#[test]
fn what_was_said_while_copying_is_copied_too() {
    let mut w = laptop("idle");
    w.r.deck.move_to_server("B4", false, T0 + 1.0);
    w.r.deck.tick(T0 + 2.0);
    until("hingeschickt", || w.received().len() == 1);
    fs::write(log_file(&w), "{}\n{\"neu\":1}\n").unwrap();
    until("Ergebnis", || {
        w.r.deck.tick(T0 + 2.1);
        w.received().len() == 2
    });
    assert!(String::from_utf8_lossy(&w.received()[1]).contains("neu"));
    until("umgezogen", || {
        w.r.deck.tick(T0 + 2.2);
        !launches(&w.r).is_empty()
    });
}

#[test]
fn if_it_fails_the_chat_stays_as_it_was() {
    let mut w = laptop("idle");
    w.takes_nothing();
    w.r.deck.move_to_server("B4", false, T0 + 1.0);
    packed(&mut w, T0 + 2.0);
    assert_eq!(label(&mut w, T0 + 3.0), "Umzug gescheitert");
    assert!(killed(&w.r).is_empty() && launches(&w.r).is_empty());
    assert_eq!(w.r.deck.wt.env_of("B4"), Env::Windows);
    assert_eq!(tile(&w.r.deck.tick(T0 + 90.0), "B4").status, Status::Idle);

    // Der Server hat alles, aber das Fenster hier lässt sich nicht beenden.
    w.takes_in(CWD);
    w.r.procs.refuse_kill.store(true, Ordering::SeqCst);
    w.r.deck.move_to_server("B4", false, T0 + 91.0);
    packed(&mut w, T0 + 92.0);
    until("zurück", || {
        w.r.deck.tick(T0 + 93.0);
        w.r.deck.acc.moves.is_empty()
    });
    assert!(launches(&w.r).is_empty());
    assert_eq!(w.r.deck.wt.env_of("B4"), Env::Windows);
    assert!(!w.r.deck.store.slot_accounts.contains_key("B4"));
    w.r.deck.tick(T0 + 94.0);
    assert_eq!(w.r.deck.session_to_resume("B4").as_deref(), Some(SID));
    assert_eq!(w.r.deck.server_offer("B4"), Offer::Move);
}

#[test]
fn it_can_be_called_off_and_waits_for_a_server_that_is_away() {
    let mut w = laptop("thinking");
    w.r.deck.move_to_server("B4", false, T0 + 1.0);
    w.r.deck.stay_on_laptop("B4");
    chat(&w, "idle");
    w.r.deck.tick(T0 + 2.0);
    assert!(!w.r.deck.packing("B4"));

    w.logins([LoginState::Missing; 3]);
    w.r.deck.move_to_server("B4", false, T0 + 3.0);
    assert_eq!(label(&mut w, T0 + 4.0), "Umzug: kein Konto dort");
    assert!(killed(&w.r).is_empty());
}

#[test]
fn only_a_chat_on_the_laptop_with_a_talk_can_go() {
    let mut w = laptop("idle");
    w.r.wt_agent("B5", 50);
    w.r.deck.wt.set_env("B5", Env::Windows);
    w.r.state("B5", json!({"slot": "B5", "status": "idle", "ts": T0}));
    w.r.deck.tick(T0 + 1.0);
    assert_eq!(w.r.deck.server_offer("B5"), Offer::Empty);
    w.r.deck.wt.set_env("B5", Env::Remote);
    assert_eq!(w.r.deck.server_offer("B5"), Offer::None);
}
