//! Reihen je Ordner (`folder_rows.rs`, Menü der ＋-Karte) gegen Attrappen: kein Test
//! öffnet ein echtes Fenster.

use std::fs;
use std::path::PathBuf;

use deck_core::folder_rows::EMPTY_ROW_GRACE_S;
use deck_core::start_folders::pinned;

use crate::tests::{Rig, rig};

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
fn a_session_in_a_new_folder_gets_its_own_row_named_after_the_folder() {
    let mut r = rig();
    r.wt_block("A", "Repos");
    let api = folder(&r, "api");
    r.deck.start_in(&s(&api), 100.0);
    let (win, f) = r.deck.wt.blocks().into_iter().find(|(w, _)| w != "A").expect("neue Reihe");
    assert_eq!(f, s(&api));
    assert_eq!(r.deck.store.bindings.get(&win).map(String::as_str), Some("api"));
    let argv = launched_in(&r);
    assert!(argv.contains(&format!("deck-{win}1")), "erster Slot der neuen Reihe: {argv:?}");
    assert!(argv.contains(&s(&api)), "im Ordner gestartet: {argv:?}");
}

#[test]
fn a_second_session_in_the_same_folder_joins_its_row_however_the_path_is_spelled() {
    let mut r = rig();
    let api = folder(&r, "api");
    r.deck.start_in(&s(&api), 100.0);
    let rows = r.deck.wt.blocks().len();
    let shouted = s(&api).to_uppercase().replace('\\', "/") + "/";
    r.deck.start_in(&shouted, 101.0);
    assert_eq!(r.deck.wt.blocks().len(), rows);
}

#[test]
fn a_missing_folder_starts_nothing_and_adds_no_row() {
    let mut r = rig();
    r.deck.start_in(&s(&r.deck.paths.app_dir.join("weg")), 100.0);
    assert!(r.deck.wt.blocks().is_empty());
    assert!(r.launcher.0.lock().unwrap().is_empty());
}

#[test]
fn resuming_a_session_opens_it_with_resume_and_no_model_or_effort_in_its_folder_row() {
    let mut r = rig();
    r.wt_block("A", "Repos");
    let web = folder(&r, "web");
    r.deck.resume_session(SID, &s(&web), 100.0);
    let argv = launched_in(&r);
    assert!(argv.contains(&s(&web)), "{argv:?}");
    assert_eq!(r.last_claude_args(), ["--resume", SID], "die Session behält Modell und Effort");
    let win = r.deck.wt.blocks().into_iter().find(|(_, f)| *f == s(&web)).map(|(w, _)| w).unwrap();
    assert_eq!(r.deck.await_new.as_ref().map(|a| a.win.as_str()), Some(win.as_str()), "die neue Kachel bekommt den Fokus");
}

#[test]
fn a_resume_with_a_bad_session_id_or_a_vanished_folder_starts_nothing() {
    let mut r = rig();
    let web = folder(&r, "web");
    r.deck.resume_session("x\"; rm -rf /", &s(&web), 100.0);
    r.deck.resume_session(SID, &s(&r.deck.paths.app_dir.join("weg")), 100.0);
    assert!(r.launcher.0.lock().unwrap().is_empty());
    assert!(r.deck.wt.blocks().is_empty());
}

#[test]
fn an_empty_row_goes_after_the_grace_but_the_home_row_stays() {
    let mut r = rig();
    r.wt_block("A", "Repos");
    r.deck.home_win = Some("A".into());
    r.wt_block("B", "api");
    r.wt_agent("B1", 41);
    r.deck.tick(1000.0);
    // Der letzte Agent geht.
    r.procs.alive.lock().unwrap().clear();
    r.deck.tick(1001.0);
    assert!(r.deck.wt.has("B"), "noch in der Frist");
    r.deck.tick(1001.0 + EMPTY_ROW_GRACE_S);
    assert!(!r.deck.wt.has("B"), "leer abgeräumt");
    assert!(!r.deck.store.bindings.contains_key("B"));
    assert!(r.deck.wt.has("A"), "die Heimat-Reihe bleibt");
}

#[test]
fn a_fresh_row_is_not_dropped_while_its_first_agent_is_still_starting() {
    let mut r = rig();
    let api = folder(&r, "api");
    r.deck.start_in(&s(&api), 1000.0);
    let win = r.deck.wt.blocks()[0].0.clone();
    r.deck.tick(1000.0 + EMPTY_ROW_GRACE_S + 1.0);
    assert!(r.deck.wt.has(&win), "das Fenster ist angefordert, nur noch nicht da");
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
