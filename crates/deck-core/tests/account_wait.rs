//! Warum ein Umzug wartet und dass es einmal im Protokoll steht (`account_wait.rs`).

use deck_core::account_rules::turn_over;
use deck_core::account_wait::{MoveWait, MoveWaits, waited_text};
use deck_core::view::Status;

#[test]
fn a_move_waits_exactly_while_the_turn_is_not_over_and_names_the_reason() {
    for status in [Status::Idle, Status::Done, Status::None, Status::Thinking, Status::Waiting, Status::Lost] {
        assert_eq!(MoveWait::of(status).is_none(), turn_over(status), "{status:?}");
    }
    assert_eq!(MoveWait::Working.line("B28", "Privat", "a2"), "Agent B28: Umzug auf Privat (a2) wartet, der Agent arbeitet noch");
    assert_eq!(MoveWait::SignedOut.line("B1", "Arbeit", "a3"), "Agent B1: Umzug auf Arbeit (a3) wartet, das Konto ist nicht angemeldet");
}

#[test]
fn only_a_wait_caused_by_the_agent_itself_can_be_forced() {
    assert!(MoveWait::Working.forcible() && MoveWait::Asking.forcible());
    assert!(!MoveWait::SignedOut.forcible() && !MoveWait::Lost.forcible());
}

#[test]
fn a_reason_is_logged_once_per_slot_again_when_it_changes_and_the_wait_is_timed_from_the_start() {
    let mut w = MoveWaits::default();
    assert!(w.note("B4", MoveWait::Working, 100.0), "erster Takt: eine Zeile");
    assert!(!w.note("B4", MoveWait::Working, 100.4) && !w.note("B4", MoveWait::Working, 250.0), "keine Zeile je Takt");
    assert!(w.note("B5", MoveWait::Working, 101.0), "je Slot");
    assert!(w.note("B4", MoveWait::Asking, 260.0), "anderer Grund: neue Zeile");
    assert_eq!(w.reason("B4"), Some(MoveWait::Asking));
    assert_eq!(w.clear("B4", 284.0), Some(184.0), "seit dem ersten Grund");
    assert_eq!((w.clear("B4", 285.0), w.reason("B4")), (None, None));
    assert!(w.note("B4", MoveWait::Working, 300.0), "ein neuer Umzug wartet neu");
    w.keep(|slot| slot != "B5");
    assert_eq!((w.reason("B5"), w.reason("B4")), (None, Some(MoveWait::Working)), "ein verschwundener Agent wartet nicht mehr");
    assert_eq!(waited_text(Some(184.2)), ", wartete 184 s");
    assert_eq!(waited_text(None), "");
}
