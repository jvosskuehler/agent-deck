//! `deck-report progress …`: der Agent sagt Schritte an und hakt sie ab. Alles gegen
//! Wegwerf-Ordner; die Programme als Prozesse stehen in `binaries.rs`.

use std::path::Path;

use deck_core::paths::{load_json, progress_path};
use deck_hooks::env::HookEnv;
use deck_hooks::progress::{parse_step, run};
use serde_json::{Value, json};

fn env_in(dir: &Path, slot: Option<&str>, now: f64) -> HookEnv {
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
        account_id: None,
        previous_line_timeout: std::time::Duration::from_secs(15),
    }
}

fn call(env: &HookEnv, args: &[&str]) -> String {
    run(&args.iter().map(|a| a.to_string()).collect::<Vec<_>>(), env)
}

fn file(env: &HookEnv) -> Option<Value> {
    load_json(&progress_path(&env.state_dir, "A1"))
}

fn done_flags(env: &HookEnv) -> Vec<bool> {
    file(env).unwrap()["steps"].as_array().unwrap().iter().map(|s| s["done"] == true).collect()
}

#[test]
fn a_plan_starts_with_all_steps_open_and_its_start_time() {
    let dir = tempfile::tempdir().unwrap();
    let env = env_in(dir.path(), Some("A1"), 1000.0);
    assert_eq!(call(&env, &["plan", "Lesen:1", "Umbauen:3", "Tests: 2.5", "Bericht"]), "progress: plan with 4 steps recorded");
    assert_eq!(
        file(&env).unwrap(),
        json!({"started": 1000.0, "updated": 1000.0, "current": null, "steps": [
            {"name": "Lesen", "weight": 1.0, "done": false, "done_at": null},
            {"name": "Umbauen", "weight": 3.0, "done": false, "done_at": null},
            {"name": "Tests", "weight": 2.5, "done": false, "done_at": null},
            {"name": "Bericht", "weight": 1.0, "done": false, "done_at": null}]})
    );
}

#[test]
fn the_file_is_no_slot_state_and_leaves_no_temp_file_behind() {
    let dir = tempfile::tempdir().unwrap();
    let env = env_in(dir.path(), Some("A1"), 1000.0);
    call(&env, &["plan", "a", "b"]);
    let names: Vec<String> = std::fs::read_dir(&env.state_dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(names, ["A1.progress"]);
    assert!(deck_core::slot_state::read_all(&env.state_dir).is_empty(), "kein Zustand eines Slots");
    assert!(deck_core::slot_state::read_live(&env.state_dir).is_empty());
}

#[test]
fn a_step_without_a_usable_weight_counts_once_and_a_name_may_contain_colons() {
    let step = |a: &str| parse_step(a).map(|s| (s.name, s.weight));
    assert_eq!(step("Tests:3"), Some(("Tests".into(), 3.0)));
    assert_eq!(step("  Tests  "), Some(("Tests".into(), 1.0)));
    assert_eq!(step("fix: login:2"), Some(("fix: login".into(), 2.0)));
    assert_eq!(step("fix: login"), Some(("fix: login".into(), 1.0)));
    assert_eq!(step("halb:0,5"), Some(("halb".into(), 0.5)));
    for bad in ["x:0", "x:-2", "x:NaN", "x:inf"] {
        assert_eq!(step(bad), Some(("x".into(), 1.0)), "{bad}");
    }
    assert_eq!(step(""), None);
    assert_eq!(step("  :3"), None);
    assert_eq!(step(&format!("{}:2", "ä".repeat(80))).unwrap().0.chars().count(), 60);
}

#[test]
fn a_plan_keeps_at_most_twelve_steps() {
    let dir = tempfile::tempdir().unwrap();
    let env = env_in(dir.path(), Some("A1"), 1000.0);
    let args: Vec<String> = std::iter::once("plan".to_string()).chain((1..=15).map(|i| format!("s{i}:1"))).collect();
    assert_eq!(run(&args, &env), "progress: plan with 12 steps recorded");
    assert_eq!(done_flags(&env).len(), 12);
}

#[test]
fn done_ticks_steps_by_number_or_name_and_ignores_unknown_ones() {
    let dir = tempfile::tempdir().unwrap();
    let mut env = env_in(dir.path(), Some("A1"), 1000.0);
    call(&env, &["plan", "Lesen:1", "Umbauen:3", "Tests:2", "Bericht"]);
    env.now = 1300.0;
    assert_eq!(call(&env, &["done", "1", "9", "0", "tests"]), "progress: step 1, 3 done (2 of 4)");
    assert_eq!(done_flags(&env), [true, false, true, false]);
    let f = file(&env).unwrap();
    assert_eq!((f["started"].clone(), f["updated"].clone(), f["steps"][0]["done_at"].clone()), (json!(1000.0), json!(1300.0), json!(1300.0)));
    env.now = 1600.0;
    assert_eq!(call(&env, &["done", "1", "UMBAUEN"]), "progress: step 1, 2 done (3 of 4)");
    assert_eq!(file(&env).unwrap()["steps"][0]["done_at"], 1300.0, "ein zweites Abhaken verschiebt den Zeitpunkt nicht");
}

#[test]
fn now_names_the_step_in_work_and_finishing_it_frees_the_mark() {
    let dir = tempfile::tempdir().unwrap();
    let env = env_in(dir.path(), Some("A1"), 1000.0);
    call(&env, &["plan", "a", "b", "c"]);
    assert_eq!(call(&env, &["now", "3"]), "progress: now at step 3 of 3");
    assert_eq!(file(&env).unwrap()["current"], 2);
    assert_eq!(call(&env, &["now", "B"]), "progress: now at step 2 of 3");
    assert_eq!(file(&env).unwrap()["current"], 1);
    call(&env, &["done", "1"]);
    assert_eq!(file(&env).unwrap()["current"], 1, "ein anderer Schritt wurde fertig");
    call(&env, &["done", "2"]);
    assert_eq!(file(&env).unwrap()["current"], Value::Null);
}

#[test]
fn clear_removes_the_plan_and_a_new_plan_replaces_the_old_one() {
    let dir = tempfile::tempdir().unwrap();
    let mut env = env_in(dir.path(), Some("A1"), 1000.0);
    call(&env, &["plan", "a", "b"]);
    call(&env, &["done", "1"]);
    env.now = 2000.0;
    call(&env, &["plan", "x", "y", "z"]);
    assert_eq!((done_flags(&env), file(&env).unwrap()["started"].clone()), (vec![false, false, false], json!(2000.0)));
    assert_eq!(call(&env, &["clear"]), "progress: plan cleared");
    assert!(file(&env).is_none());
    assert_eq!(call(&env, &["clear"]), "progress: no plan to clear");
    assert!(call(&env, &["done", "1"]).starts_with("progress: no plan recorded"));
    assert!(file(&env).is_none());
}

#[test]
fn without_a_slot_nothing_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let env = env_in(dir.path(), None, 1000.0);
    assert_eq!(call(&env, &["plan", "a", "b"]), "progress: not an Agent Deck session, nothing recorded");
    assert!(!env.state_dir.exists());
}

#[test]
fn input_that_makes_no_sense_leaves_the_file_as_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let mut env = env_in(dir.path(), Some("A1"), 1000.0);
    call(&env, &["plan", "a", "b"]);
    let before = std::fs::read(progress_path(&env.state_dir, "A1")).unwrap();
    env.now = 5000.0;
    for args in [&[][..], &["unsinn"], &["plan"], &["plan", "", " :3"], &["done"], &["done", "7", "-1", "gibt es nicht"], &["now"], &["now", "0"], &["done", "99999999999999999999999"]] {
        let said = call(&env, args);
        assert!(said.starts_with("progress: ") && !said.contains('\n'), "{args:?}: {said}");
        assert_eq!(std::fs::read(progress_path(&env.state_dir, "A1")).unwrap(), before, "{args:?}");
    }
}

#[test]
fn a_broken_file_counts_as_no_plan_and_a_new_plan_heals_it() {
    let dir = tempfile::tempdir().unwrap();
    let env = env_in(dir.path(), Some("A1"), 1000.0);
    std::fs::create_dir_all(&env.state_dir).unwrap();
    std::fs::write(progress_path(&env.state_dir, "A1"), "{kaputt").unwrap();
    assert!(call(&env, &["done", "1"]).starts_with("progress: no plan recorded"));
    assert_eq!(call(&env, &["plan", "a"]), "progress: plan with 1 steps recorded");
}

#[test]
fn closing_an_agent_takes_its_plan_along() {
    let dir = tempfile::tempdir().unwrap();
    let env = env_in(dir.path(), Some("A1"), 1000.0);
    call(&env, &["plan", "a", "b"]);
    deck_core::slot_state::clear_state(&env.state_dir, "A1");
    assert!(file(&env).is_none(), "der Nachfolger im Slot erbt keinen Plan");
}
