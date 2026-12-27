//! Die Statuszeile schreibt die Auslastung des Kontos je Konto mit (`usage_live`).

use std::path::Path;

use deck_core::claude::usage_live;
use deck_hooks::env::HookEnv;
use deck_hooks::statusline::{note_rate_limits, run};
use serde_json::{Map, Value, json};

fn env_in(dir: &Path, slot: Option<&str>, account_id: Option<&str>, now: f64) -> HookEnv {
    HookEnv {
        state_dir: dir.join("state"),
        app_dir: dir.to_path_buf(),
        claude_settings: dir.join("settings.json"),
        agent_slot: slot.map(String::from),
        cwd: None,
        now,
        wsl: None,
        on_server: false,
        account: None,
        account_id: account_id.map(String::from),
        previous_line_timeout: std::time::Duration::from_secs(15),
    }
}

fn input(session: f64, week: f64) -> Map<String, Value> {
    let v = json!({"rate_limits": {
        "five_hour": {"used_percentage": session, "resets_at": 5000.0},
        "seven_day": {"used_percentage": week, "resets_at": 90000.0}}});
    v.as_object().unwrap().clone()
}

#[test]
fn the_rate_limits_of_an_answer_land_in_the_file_of_the_agents_account() {
    let d = tempfile::tempdir().unwrap();
    note_rate_limits(&env_in(d.path(), Some("B1"), Some("a2"), 1000.0), &input(97.6, 40.0));
    let live = usage_live::read(&d.path().join("state"), "a2").unwrap();
    assert_eq!(live.session.unwrap().percent, 98);
    assert_eq!(live.week.unwrap().resets_at, Some(90000.0));
    assert!(usage_live::read(&d.path().join("state"), "main").is_none());
}

#[test]
fn without_an_account_id_the_main_account_is_meant() {
    let d = tempfile::tempdir().unwrap();
    note_rate_limits(&env_in(d.path(), Some("B1"), None, 1000.0), &input(10.0, 20.0));
    assert!(usage_live::read(&d.path().join("state"), "main").is_some());
}

#[test]
fn an_id_that_could_leave_the_folder_writes_nothing() {
    let d = tempfile::tempdir().unwrap();
    note_rate_limits(&env_in(d.path(), Some("B1"), Some("..\\x"), 1000.0), &input(10.0, 20.0));
    assert!(!d.path().join("state").join(usage_live::DIR_NAME).exists());
}

fn stdin(session: f64, cost: f64) -> Vec<u8> {
    serde_json::to_vec(&json!({"model": "opus", "cost": {"total_cost_usd": cost}, "rate_limits": {"five_hour": {"used_percentage": session, "resets_at": 5000.0}}})).unwrap()
}

#[test]
fn only_a_session_that_got_an_answer_since_the_last_run_reports_its_numbers() {
    let d = tempfile::tempdir().unwrap();
    let state = d.path().join("state");
    run(&env_in(d.path(), Some("B1"), Some("a2"), 1000.0), Some(&stdin(60.0, 1.0)));
    assert!(usage_live::read(&state, "a2").is_none(), "erster Lauf: niemand weiß, wie alt die Zahlen sind");
    run(&env_in(d.path(), Some("B1"), Some("a2"), 1015.0), Some(&stdin(60.0, 1.0)));
    assert!(usage_live::read(&state, "a2").is_none(), "keine neue Antwort");
    run(&env_in(d.path(), Some("B1"), Some("a2"), 1030.0), Some(&stdin(61.0, 1.2)));
    assert_eq!(usage_live::read(&state, "a2").unwrap().ts, 1030.0);
}

#[test]
fn a_resting_session_never_overwrites_the_numbers_of_a_working_one() {
    let d = tempfile::tempdir().unwrap();
    let state = d.path().join("state");
    run(&env_in(d.path(), Some("B1"), Some("a2"), 1000.0), Some(&stdin(60.0, 1.0)));
    run(&env_in(d.path(), Some("B2"), Some("a2"), 1000.0), Some(&stdin(60.0, 3.0)));
    run(&env_in(d.path(), Some("B2"), Some("a2"), 1010.0), Some(&stdin(98.0, 3.5)));
    run(&env_in(d.path(), Some("B1"), Some("a2"), 1015.0), Some(&stdin(60.0, 1.0)));
    let live = usage_live::read(&state, "a2").unwrap();
    assert_eq!((live.ts, live.session.unwrap().percent), (1010.0, 98));
}

#[test]
fn a_status_line_without_slot_or_rate_limits_writes_no_usage() {
    let d = tempfile::tempdir().unwrap();
    let state = d.path().join("state");
    run(&env_in(d.path(), None, Some("a2"), 1000.0), Some(&stdin(5.0, 1.0)));
    run(&env_in(d.path(), None, Some("a2"), 1010.0), Some(&stdin(6.0, 2.0)));
    assert!(usage_live::read(&state, "a2").is_none(), "ohne Slot gehört die Sitzung nicht zum Deck");
    let plain = |cost: f64| serde_json::to_vec(&json!({"model": "opus", "cost": {"total_cost_usd": cost}})).unwrap();
    run(&env_in(d.path(), Some("B1"), Some("a2"), 1000.0), Some(&plain(1.0)));
    run(&env_in(d.path(), Some("B1"), Some("a2"), 1010.0), Some(&plain(2.0)));
    assert!(usage_live::read(&state, "a2").is_none());
}

#[test]
fn an_agent_in_wsl_reports_under_the_login_of_the_distro_never_under_the_main_account() {
    let d = tempfile::tempdir().unwrap();
    let wsl = Some(deck_core::wsl::Wsl::new("Ubuntu", "/home/dev", "/mnt/"));
    note_rate_limits(&HookEnv { wsl, ..env_in(d.path(), Some("B1"), None, 1000.0) }, &input(98.0, 20.0));
    let state = d.path().join("state");
    assert!(usage_live::read(&state, "main").is_none());
    assert_eq!(usage_live::read(&state, usage_live::WSL_LOGIN).unwrap().session.unwrap().percent, 98);
}
