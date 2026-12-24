//! Umzug und Modellwechsel eines Chats, der im Hintergrund läuft (`background_chats.rs`),
//! und welche Session ein zweiter Neustart fortsetzt. Alles gegen Attrappen.

use std::sync::atomic::Ordering;

use deck_core::account_settle::SETTLE_S;
use serde_json::json;

use crate::tests_accounts::{agent, killed, shell_at, state_on_disk, three_accounts};

const SID: &str = "f9cc922b-c282-46f1-afa7-97d71d17b0b9";
const COPY: &str = "0a0a0a0a-c282-46f1-afa7-97d71d17b0b9";
const T0: f64 = 5_000.0;

#[test]
fn a_chat_in_the_background_is_stopped_before_its_window_moves() {
    let mut r = three_accounts();
    agent(&r, "B4", 40, "idle");
    r.background.running.lock().unwrap().insert(SID.into(), "j1".into());
    r.deck.tick(T0);
    r.deck.set_default_account("a2").unwrap();
    r.deck.tick(T0 + 1.0);
    r.deck.tick(T0 + 1.0 + SETTLE_S);
    assert_eq!(*r.background.stopped.lock().unwrap(), ["j1"]);
    assert!(killed(&r).is_empty(), "erst wenn der Hintergrund-Chat beendet ist");
    r.deck.tick(T0 + 2.0 + SETTLE_S);
    assert_eq!(killed(&r), [40]);
    assert_eq!(&r.last_claude_args()[..2], ["--resume", SID]);
}

#[test]
fn a_background_chat_that_does_not_stop_keeps_its_window_and_is_tried_again_after_a_minute() {
    let mut r = three_accounts();
    agent(&r, "B4", 40, "idle");
    r.background.running.lock().unwrap().insert(SID.into(), "j1".into());
    r.background.refuse.store(true, Ordering::SeqCst);
    r.deck.tick(T0);
    r.deck.set_default_account("a2").unwrap();
    for t in [1.0, 4.0, 5.0, 20.0, 50.0] {
        r.deck.tick(T0 + t);
    }
    assert!(killed(&r).is_empty());
    r.background.refuse.store(false, Ordering::SeqCst);
    r.deck.tick(T0 + 70.0);
    r.deck.tick(T0 + 71.0);
    assert_eq!(killed(&r), [40]);
}

#[test]
fn switching_now_by_hand_does_not_wait_for_the_reply_of_a_stopped_background_chat() {
    let mut r = three_accounts();
    agent(&r, "B4", 40, "thinking");
    r.background.running.lock().unwrap().insert(SID.into(), "j1".into());
    r.deck.set_agent_account("B4", Some("a2")).unwrap();
    r.deck.tick(T0);
    r.deck.tick(T0 + 1.0);
    assert!(killed(&r).is_empty());
    r.deck.move_agent_now("B4", T0 + 2.0).unwrap();
    r.deck.tick(T0 + 3.0);
    assert_eq!(killed(&r), [40], "die Kachel sagt weiter, er arbeite: das meldet niemand mehr ab");
}

#[test]
fn after_a_move_as_a_copy_the_state_names_the_copy_so_a_second_restart_does_not_go_back() {
    let mut r = three_accounts();
    agent(&r, "B4", 40, "idle");
    r.deck.tick(T0);
    let copy = r.deck.paths.app_dir.join(format!("{COPY}.jsonl"));
    std::fs::write(&copy, "{}\n").unwrap();
    r.deck.acc.carry.insert("B4".into());
    r.deck.acc.sessions.insert("B4".into(), COPY.into());
    shell_at(&r, "B4", 41, T0 + 5.0);
    r.deck.tick(T0 + 6.0);
    let st = state_on_disk(&r, "B4").unwrap();
    assert_eq!(st["session_id"], json!(COPY));
    assert_eq!(st["transcript"], json!(copy.to_string_lossy()));
    assert_eq!(r.deck.session_to_resume("B4").as_deref(), Some(COPY));
}
