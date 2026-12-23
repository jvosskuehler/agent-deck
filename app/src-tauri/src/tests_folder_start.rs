//! Sessions in anderen Ordnern (`folder_start.rs`, Menü der ＋-Karte) gegen Attrappen:
//! kein Test öffnet ein echtes Fenster.

use std::fs;
use std::path::PathBuf;

use deck_core::restore::Env;
use deck_core::start_folders::pinned;

use crate::tests::{Rig, rig};
use crate::tests_accounts::three_accounts;

const SID: &str = "f9cc922b-c282-46f1-afa7-97d71d17b0b9";

fn folder(r: &Rig, name: &str) -> PathBuf {
    let p = r.deck.paths.app_dir.join("Repos").join(name);
    fs::create_dir_all(&p).unwrap();
    p
}

fn s(p: &std::path::Path) -> String {
    p.to_string_lossy().into_owned()
}

fn launched_in(r: &Rig) -> Vec<String> {
    r.launcher.0.lock().unwrap().last().cloned().expect("kein Start")
}

#[test]
fn a_session_in_another_folder_joins_the_existing_row_and_runs_in_its_folder() {
    let mut r = rig();
    r.wt_block("A", "Repos");
    let api = folder(&r, "api");
    r.deck.start_in(Env::Windows, &s(&api), 100.0);
    assert_eq!(r.deck.wt.blocks().len(), 1, "keine zweite Reihe");
    let argv = launched_in(&r);
    assert!(argv.contains(&"deck-A1".to_string()), "erster Slot der Reihe: {argv:?}");
    assert!(argv.contains(&s(&api)), "im Ordner gestartet: {argv:?}");
    assert_eq!(r.deck.restore.started_in.get("A1"), Some(&s(&api)), "wiederhergestellt wird im Ordner");
}

#[test]
fn without_any_row_the_first_session_opens_one_over_its_folder() {
    let mut r = rig();
    let api = folder(&r, "api");
    r.deck.start_in(Env::Windows, &s(&api), 100.0);
    assert_eq!(r.deck.wt.blocks(), [("A".to_string(), s(&api))]);
    assert_eq!(r.deck.store.bindings.get("A").map(String::as_str), Some("api"));
    let web = folder(&r, "web");
    r.deck.start_in(Env::Windows, &s(&web), 101.0);
    assert_eq!(r.deck.wt.blocks().len(), 1, "die zweite kommt in dieselbe Reihe");
}

#[test]
fn a_missing_folder_starts_nothing_and_adds_no_row() {
    let mut r = rig();
    r.deck.start_in(Env::Windows, &s(&r.deck.paths.app_dir.join("weg")), 100.0);
    assert!(r.deck.wt.blocks().is_empty());
    assert!(r.launcher.0.lock().unwrap().is_empty());
}

#[test]
fn resuming_a_session_opens_it_with_resume_and_no_model_or_effort_in_its_folder() {
    let mut r = rig();
    r.wt_block("A", "Repos");
    let web = folder(&r, "web");
    r.deck.resume_session(Env::Windows, SID, &s(&web), 100.0);
    let argv = launched_in(&r);
    assert!(argv.contains(&s(&web)), "{argv:?}");
    assert_eq!(r.last_claude_args(), ["--resume", SID], "die Session behält Modell und Effort");
    assert_eq!(r.deck.wt.blocks().len(), 1);
    assert_eq!(r.deck.await_new.as_ref().map(|a| a.win.as_str()), Some("A"), "die neue Kachel bekommt den Fokus");
}

#[test]
fn a_resume_with_a_bad_session_id_or_a_vanished_folder_starts_nothing() {
    let mut r = rig();
    let web = folder(&r, "web");
    r.deck.resume_session(Env::Windows, "x\"; rm -rf /", &s(&web), 100.0);
    r.deck.resume_session(Env::Windows, SID, &s(&r.deck.paths.app_dir.join("weg")), 100.0);
    assert!(r.launcher.0.lock().unwrap().is_empty());
    assert!(r.deck.wt.blocks().is_empty());
}

#[test]
fn pins_are_saved_once_and_removed_again() {
    let mut r = rig();
    let api = folder(&r, "api");
    r.deck.pin_folder(&s(&api));
    r.deck.pin_folder(&s(&api));
    assert_eq!(pinned(&r.deck.store.settings), [s(&api)]);
    let on_disk: serde_json::Value = serde_json::from_str(&fs::read_to_string(r.deck.paths.app_dir.join("deck_settings.json")).unwrap()).unwrap();
    assert_eq!(on_disk["pinned_folders"][0].as_str(), Some(s(&api).as_str()));
    r.deck.unpin_folder(&s(&api));
    assert!(pinned(&r.deck.store.settings).is_empty());
}

#[test]
fn a_resumed_session_runs_under_the_default_account() {
    let mut r = three_accounts();
    r.deck.set_default_account("a2").unwrap();
    let web = folder(&r, "web");
    r.deck.resume_session(Env::Windows, SID, &s(&web), 100.0);
    let slot = r.deck.await_new.as_ref().and_then(|a| a.target.clone()).expect("kein Start");
    assert_eq!(r.deck.store.slot_accounts.get(&slot).map(|a| a.account.as_str()), Some("a2"));
}

#[test]
fn a_new_session_shows_the_mode_it_starts_in_until_claude_reports_one() {
    let mut r = rig();
    r.wt_block("A", "Repos");
    fs::create_dir_all(r.deck.paths.claude_settings.parent().unwrap()).unwrap();
    fs::write(&r.deck.paths.claude_settings, r#"{"permissions": {"defaultMode": "bypassPermissions"}}"#).unwrap();
    r.wt_agent("A1", 77);
    let mode = |r: &mut Rig, now| r.deck.tick(now).blocks[0].tiles[0].mode.clone();
    assert_eq!(mode(&mut r, 100.0), "bypass");
    r.state("A1", serde_json::json!({"slot": "A1", "status": "idle", "ts": 101.0, "mode": "plan"}));
    assert_eq!(mode(&mut r, 102.0), "plan", "gemeldet geht vor");
}
