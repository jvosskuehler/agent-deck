//! Zuletzt geschlossenen Chat wieder öffnen (`closed_reopen.rs`) gegen Attrappen: kein
//! Test öffnet ein echtes Fenster.

use serde_json::json;

use crate::tests::{Rig, rig};

const SID: &str = "f9cc922b-c282-46f1-afa7-97d71d17b0b9";
const T0: f64 = 5_000.0;

/// Block B mit einem Agenten B4, der schon ein Gespräch hat.
fn talking_agent() -> Rig {
    let mut r = rig();
    r.wt_block("B", "Repos");
    r.wt_agent("B4", 40);
    r.state("B4", json!({"slot": "B4", "status": "idle", "ts": T0 - 10.0, "session_id": SID, "prompt": "hallo", "effort": "high"}));
    r.deck.tick(T0);
    r
}

fn launches(r: &Rig) -> usize {
    r.launcher.0.lock().unwrap().len()
}

#[test]
fn a_chat_closed_on_the_tile_comes_back_with_its_session_in_its_place() {
    let mut r = talking_agent();
    r.deck.close_agent("B4");
    r.procs.alive.lock().unwrap().clear();
    r.deck.tick(T0 + 1.0);
    r.deck.reopen_closed(T0 + 2.0);
    assert_eq!(launches(&r), 1);
    let argv = r.launcher.0.lock().unwrap()[0].clone();
    assert!(argv.contains(&"deck-B4".to_string()), "unter dem alten Slot: {argv:?}");
    let args = r.last_claude_args();
    assert_eq!(&args[..2], ["--resume", SID]);
    assert!(args.windows(2).any(|w| w == ["--effort", "high"]), "{args:?}");
    assert_eq!(r.deck.active_slot.as_deref(), Some("B4"));
}

#[test]
fn a_window_closed_by_hand_can_be_reopened_too() {
    let mut r = talking_agent();
    r.desk.set_input_idle(2.0);
    r.procs.alive.lock().unwrap().clear();
    r.deck.tick(T0 + 1.0);
    r.deck.reopen_closed(T0 + 2.0);
    assert_eq!(&r.last_claude_args()[..2], ["--resume", SID]);
}

#[test]
fn the_key_takes_each_closed_chat_only_once() {
    let mut r = talking_agent();
    r.deck.close_agent("B4");
    r.deck.reopen_closed(T0 + 1.0);
    r.deck.reopen_closed(T0 + 2.0);
    assert_eq!(launches(&r), 1);
}

#[test]
fn without_a_closed_chat_the_key_does_nothing() {
    let mut r = talking_agent();
    r.deck.reopen_closed(T0 + 1.0);
    assert_eq!(launches(&r), 0);
}

#[test]
fn a_chat_without_conversation_is_not_offered_again() {
    let mut r = rig();
    r.wt_block("B", "Repos");
    r.wt_agent("B4", 40);
    r.state("B4", json!({"slot": "B4", "status": "idle", "ts": T0 - 10.0}));
    r.deck.tick(T0);
    r.deck.close_agent("B4");
    r.deck.reopen_closed(T0 + 1.0);
    assert_eq!(launches(&r), 0);
}
