//! Der Startordner eines Chats (`deck_core::start_dir`) im Abbild, beim Fortsetzen nach
//! Absturz und beim Kontoumzug, gegen Attrappen.

use std::path::PathBuf;

use deck_core::account_settle::SETTLE_S;
use deck_core::crash_resume::RESUME_DELAY_S;
use deck_core::restore_plan::START_DELAY_S;
use serde_json::{Value, json};

use crate::tests::{Rig, rig};
use crate::tests_accounts::{launches, shell_at, three_accounts};
use crate::tests_restore::{NEW, T0, reboot, sid, snapshot};

/// Startordner und ein worktree darin, beide auf der Platte.
fn folders(r: &Rig) -> (String, String) {
    let start = r.deck.paths.app_dir.join("Repos");
    let sub = start.join("wt").join("x");
    std::fs::create_dir_all(&sub).unwrap();
    (start.to_string_lossy().into_owned(), sub.to_string_lossy().into_owned())
}

/// Das Transcript liegt im Projektordner des Startordners, wie Claude Code ihn benennt.
fn transcript_for(r: &Rig, start: &str) -> String {
    let project: String = start.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let dir: PathBuf = r.deck.paths.app_dir.join("projects").join(project);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join(format!("{}.jsonl", sid(1)));
    std::fs::write(&file, "{}\n").unwrap();
    file.to_string_lossy().into_owned()
}

fn report(r: &Rig, slot: &str, cwd: &str, transcript: &str) {
    r.state(slot, json!({"slot": slot, "status": "idle", "ts": T0 - 10.0, "session_id": sid(1), "cwd": cwd, "transcript": transcript}));
}

fn cwd_in_snapshot(r: &Rig) -> Value {
    snapshot(r)["chats"][0]["cwd"].clone()
}

fn opened_in(r: &Rig, dir: &str) -> bool {
    launches(r).last().is_some_and(|argv| argv.iter().any(|a| a == dir))
}

#[test]
fn a_chat_that_wanders_into_a_worktree_keeps_its_start_folder_in_the_snapshot() {
    let mut r = rig();
    r.wt_block("B", "Repos");
    r.session.set(NEW.0, NEW.1);
    let (start, sub) = folders(&r);
    shell_at(&r, "B1", 41, NEW.1 + 60.0);
    // Ohne passendes Transcript: der zuerst gemeldete Ordner bleibt.
    report(&r, "B1", &start, "C:/anderswo/s.jsonl");
    r.deck.tick(T0);
    report(&r, "B1", &sub, "C:/anderswo/s.jsonl");
    r.deck.tick(T0 + 1.0);
    assert_eq!(cwd_in_snapshot(&r), json!(start));

    // Mit Transcript: auch ein schon gewanderter erster Blick findet den Startordner.
    let mut r = rig();
    r.wt_block("B", "Repos");
    r.session.set(NEW.0, NEW.1);
    let (start, sub) = folders(&r);
    shell_at(&r, "B1", 41, NEW.1 + 60.0);
    let transcript = transcript_for(&r, &start);
    report(&r, "B1", &sub, &transcript);
    r.deck.tick(T0);
    assert_eq!(cwd_in_snapshot(&r), json!(start));

    reboot(&mut r);
    r.deck.tick(T0 + 300.0);
    r.deck.tick(T0 + 300.0 + START_DELAY_S);
    assert!(opened_in(&r, &start), "wiederhergestellt im Startordner: {:?}", launches(&r));
}

#[test]
fn a_crashed_chat_is_resumed_in_its_start_folder() {
    let mut r = rig();
    r.wt_block("B", "Repos");
    r.session.set(NEW.0, NEW.1);
    let (start, sub) = folders(&r);
    shell_at(&r, "B1", 41, NEW.1 + 60.0);
    let transcript = transcript_for(&r, &start);
    report(&r, "B1", &sub, &transcript);
    r.deck.tick(T0);
    r.desk.set_input_idle(3600.0);
    r.procs.alive.lock().unwrap().clear();
    r.deck.tick(T0 + 1.0);
    r.deck.tick(T0 + 1.0 + RESUME_DELAY_S);
    assert!(opened_in(&r, &start), "{:?}", launches(&r));
}

#[test]
fn an_account_move_reopens_the_chat_in_its_start_folder() {
    let mut r = three_accounts();
    let (start, sub) = folders(&r);
    let transcript = transcript_for(&r, &start);
    r.wt_agent("B4", 40);
    report(&r, "B4", &sub, &transcript);
    r.desk.set_input_idle(3600.0);
    r.deck.tick(T0 - SETTLE_S);
    r.deck.set_default_account("a2").unwrap();
    r.deck.tick(T0 + 1.0 - SETTLE_S);
    r.deck.tick(T0 + 1.0);
    assert_eq!(launches(&r).len(), 1, "Umzug begonnen");
    assert!(opened_in(&r, &start), "{:?}", launches(&r));
}

#[test]
fn an_agent_that_outlives_the_deck_still_names_its_folder_afterwards() {
    let mut r = rig();
    r.wt_block("B", "Repos");
    r.session.set(NEW.0, NEW.1);
    let api = r.deck.paths.app_dir.join("Repos").join("api");
    std::fs::create_dir_all(&api).unwrap();
    let api = api.to_string_lossy().into_owned();
    shell_at(&r, "B1", 41, NEW.1 + 60.0);
    report(&r, "B1", &api, "C:/anderswo/s.jsonl");
    r.deck.tick(T0);
    let session = std::sync::Arc::clone(&r.deck.restore.session);
    r.deck.restore = Default::default();
    r.deck.restore.session = session;
    r.deck.plan_restore(T0 + 5.0);
    assert_eq!(r.deck.restore.started_in.get("B1"), Some(&api));
}
