//! Ein Umzug, der mittendrin unterbrochen wird: der Agent wird geschlossen, bevor seine
//! neue Shell da ist, oder das Deck selbst endet in der Lücke ohne Shell.

use deck_core::account_settle::SETTLE_S;
use deck_core::crash_resume::{LAUNCH_WAIT_S, RESUME_DELAY_S, RETRY_DELAY_S};

use crate::deck::Deck;
use crate::services::Services;
use crate::tests::{Rig, clock};
use crate::tests_accounts::{agent, dir_of, entry, killed, launches, shell_at, three_accounts};
use crate::worker::Worker;
use crate::wt_host::WtHost;

const T0: f64 = 5_000.0;

/// B4 läuft idle unter dem Hauptkonto, der Standard geht auf Privat: der Umzug beginnt,
/// die alte Shell ist beendet, die neue hat sich noch nicht gemeldet.
fn in_the_gap() -> Rig {
    let mut r = three_accounts();
    agent(&r, "B4", 40, "idle");
    r.desk.set_input_idle(3600.0);
    r.deck.tick(T0 - SETTLE_S);
    r.deck.set_default_account("a2").unwrap();
    r.deck.tick(T0 + 1.0 - SETTLE_S);
    r.deck.tick(T0 + 1.0);
    assert_eq!((killed(&r), launches(&r).len()), (vec![40], 1), "Umzug begonnen");
    r.procs.alive.lock().unwrap().clear();
    r
}

/// Ein frisches Deck über denselben Dateien, wie nach Beenden und neu Starten.
fn restart_deck(r: &mut Rig) {
    let wt = WtHost::new(r.deck.wt.setup_for_tests(), r.deck.wt.effects_for_tests(), Worker::inline(), clock);
    r.deck = Deck::new(r.deck.paths.clone(), wt, r.desk.clone(), Services::inert());
    r.deck.acc.dirs = r.accounts.clone();
}

#[test]
fn closing_an_agent_before_the_new_shell_of_its_move_shows_up_keeps_it_closed() {
    let mut r = in_the_gap();
    r.deck.close_agent("B4");
    assert!(!r.deck.store.slot_accounts.contains_key("B4"), "der Eintrag ist vergessen");
    // Das Fenster war schon unterwegs: seine Shell kommt noch und wird beendet.
    shell_at(&r, "B4", 41, T0 + 2.0);
    let v = r.deck.tick(T0 + 3.0);
    assert!(killed(&r).contains(&41), "die verspätete Shell endet: {:?}", killed(&r));
    assert!(v.blocks.iter().flat_map(|b| b.tiles.iter()).all(|t| t.slot != "B4"), "keine Kachel");
    r.procs.alive.lock().unwrap().clear();
    r.deck.tick(T0 + 4.0);
    r.deck.tick(T0 + 200.0);
    assert_eq!(launches(&r).len(), 1, "kein zweiter Versuch, kein Fortsetzen");
    assert!(r.deck.acc.moves.is_empty() && r.deck.resumes.is_empty());
}

/// Der Arbeiter der Attrappe startet sofort; so steht die Marke, wenn das Deck vor dem
/// Start des neuen Fensters endete.
fn ended_before_the_launch(r: &Rig) {
    let marker = r.deck.paths.state_dir.join(format!("B4{}", deck_core::wt::RESTART_SUFFIX));
    assert!(marker.exists(), "die Marke des Neustarts liegt da");
    std::fs::write(marker, r#"{"launched":false}"#).unwrap();
}

#[test]
fn a_deck_that_ends_in_the_middle_of_a_move_resumes_the_agent_under_its_new_account() {
    let mut r = in_the_gap();
    ended_before_the_launch(&r);
    restart_deck(&mut r);
    // Wer das Deck eben neu gestartet hat, sitzt am Rechner: das hält hier nicht auf.
    r.desk.set_input_idle(1.0);
    r.deck.tick(T0 + 10.0);
    assert_eq!(launches(&r).len(), 1, "erst nach der Wartezeit");
    r.deck.tick(T0 + 10.0 + RESUME_DELAY_S);
    assert_eq!(launches(&r).len(), 2, "der Agent kommt wieder");
    assert!(launches(&r)[1].contains(&"deck-B4".to_string()), "im selben Slot");
    let spec = r.last_spec();
    assert_eq!(spec["config_dir"], serde_json::json!(dir_of(&r, "a2").to_string_lossy()), "unter dem Zielkonto");
    assert_eq!(&r.last_claude_args()[..2], ["--resume", "f9cc922b-c282-46f1-afa7-97d71d17b0b9"]);
    assert_eq!(r.deck.store.slot_accounts.get("B4"), Some(&entry("a2", false, None)));
}

#[test]
fn a_move_that_finished_before_the_deck_ended_is_not_resumed_again() {
    let mut r = in_the_gap();
    shell_at(&r, "B4", 41, T0 + 2.0);
    restart_deck(&mut r);
    r.deck.tick(T0 + 10.0);
    r.deck.tick(T0 + 10.0 + RESUME_DELAY_S);
    assert_eq!(launches(&r).len(), 1);
    assert!(r.deck.resumes.is_empty());
}

#[test]
fn a_new_window_already_launched_when_the_deck_ended_is_waited_for_and_not_opened_twice() {
    let mut r = in_the_gap();
    restart_deck(&mut r);
    r.deck.tick(T0 + 10.0);
    // Das Fenster des Umzugs meldet sich erst jetzt.
    shell_at(&r, "B4", 41, T0 + 11.0);
    r.deck.tick(T0 + 12.0);
    r.deck.tick(T0 + 12.0 + RESUME_DELAY_S + LAUNCH_WAIT_S + RETRY_DELAY_S);
    assert_eq!(launches(&r).len(), 1);
    assert!(r.deck.resumes.is_empty());
}

#[test]
fn a_new_window_launched_before_the_deck_ended_that_never_shows_up_is_opened_once_more() {
    let mut r = in_the_gap();
    restart_deck(&mut r);
    r.deck.tick(T0 + 10.0);
    r.deck.tick(T0 + 10.0 + RESUME_DELAY_S);
    assert_eq!(launches(&r).len(), 1, "erst auf das schon gestartete Fenster warten");
    r.deck.tick(T0 + 10.0 + LAUNCH_WAIT_S);
    r.deck.tick(T0 + 10.0 + LAUNCH_WAIT_S + RETRY_DELAY_S);
    assert_eq!(launches(&r).len(), 2);
    assert_eq!(r.last_spec()["config_dir"], serde_json::json!(dir_of(&r, "a2").to_string_lossy()));
}

#[test]
fn a_move_that_lands_leaves_no_marker_behind() {
    let r = &mut in_the_gap();
    let marker = r.deck.paths.state_dir.join(format!("B4{}", deck_core::wt::RESTART_SUFFIX));
    assert!(marker.exists());
    shell_at(r, "B4", 41, T0 + 2.0);
    r.deck.tick(T0 + 3.0);
    assert!(r.deck.acc.moves.is_empty() && !marker.exists());
}

#[test]
fn a_deck_that_ends_before_the_old_shell_was_ended_keeps_the_agent_under_its_old_account() {
    let mut r = in_the_gap();
    // Die alte Shell lebt noch: das Deck endete, bevor der Arbeiter sie beendet hatte.
    let marker = r.deck.paths.state_dir.join(format!("B4{}", deck_core::wt::RESTART_SUFFIX));
    std::fs::write(marker, r#"{"launched":false,"old_pid":40,"old_account":"main"}"#).unwrap();
    r.wt_agent("B4", 40);
    restart_deck(&mut r);
    let v = r.deck.tick(T0 + 10.0);
    let a = crate::tests_accounts::tile(&v, "B4").account.unwrap();
    assert_eq!((a.id.as_str(), a.moving_to.as_deref()), ("main", Some("Privat")), "läuft unter dem Hauptkonto, soll nach Privat");
    assert!(!r.deck.store.slot_accounts.contains_key("B4"));
    r.deck.tick(T0 + 10.0 + SETTLE_S);
    assert_eq!(killed(&r), vec![40, 40], "der Umzug läuft noch einmal");
    assert_eq!(r.deck.store.slot_accounts.get("B4"), Some(&entry("a2", false, None)));
}

#[test]
fn no_account_move_begins_or_retries_while_windows_is_shutting_down() {
    let mut r = three_accounts();
    agent(&r, "B4", 40, "idle");
    r.desk.set_input_idle(3600.0);
    r.deck.tick(T0 - SETTLE_S);
    r.deck.set_default_account("a2").unwrap();
    r.deck.restore.ending.store(crate::restore::ENDING, std::sync::atomic::Ordering::SeqCst);
    r.deck.tick(T0 + 1.0 - SETTLE_S);
    r.deck.tick(T0 + 1.0);
    r.deck.tick(T0 + 30.0);
    assert!(killed(&r).is_empty() && launches(&r).is_empty(), "beim Herunterfahren zieht keiner um");

    let mut r = in_the_gap();
    r.deck.restore.ending.store(crate::restore::ENDING, std::sync::atomic::Ordering::SeqCst);
    r.deck.tick(T0 + 2.0 + LAUNCH_WAIT_S);
    assert_eq!(launches(&r).len(), 1, "kein zweiter Versuch während des Herunterfahrens");
}
