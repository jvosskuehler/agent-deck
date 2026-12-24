//! Die Warteschlange des Wiederherstellens (`restore.rs`) gegen Attrappen: Uhrsprünge,
//! späte Fenster, nicht angenommene Starts, schon offene Fenster.

use std::cell::Cell;

use deck_core::restore_plan::START_DELAY_S;

use crate::tests::Rig;
use serde_json::json;

use crate::tests_restore::{T0, sid, snapshot, three_chats_before_a_restart, two_open_chats, window_names};

thread_local! {
    static MONO: Cell<f64> = const { Cell::new(0.0) };
}

fn fake_mono() -> f64 {
    MONO.with(Cell::get)
}

/// Ein Takt zur Wanduhr `wall`, die monotone Uhr steht auf `mono`.
fn tick_at(r: &mut Rig, wall: f64, mono: f64) {
    MONO.with(|m| m.set(mono));
    r.deck.tick(wall);
}

#[test]
fn a_jump_of_the_wall_clock_while_restoring_does_not_open_the_same_chat_twice() {
    let mut r = three_chats_before_a_restart();
    r.deck.mono = Some(fake_mono);
    tick_at(&mut r, T0, 0.0);
    tick_at(&mut r, T0 + START_DELAY_S, START_DELAY_S);
    assert_eq!(window_names(&r), ["B1"]);
    // Der Zeitserver stellt die Uhr um zwei Minuten vor, das Fenster braucht noch 40 s.
    let jumped = T0 + START_DELAY_S + 120.0;
    for i in 1..=80 {
        tick_at(&mut r, jumped + f64::from(i), START_DELAY_S + f64::from(i) * 0.5);
    }
    assert_eq!(window_names(&r), ["B1"], "kein zweites Fenster derselben Session");
    r.wt_agent("B1", 801);
    tick_at(&mut r, jumped + 81.0, START_DELAY_S + 41.0);
    tick_at(&mut r, jumped + 83.0, START_DELAY_S + 43.0);
    assert_eq!(window_names(&r), ["B1", "B3"], "die Reihe geht weiter");
}

#[test]
fn a_window_that_windows_terminal_restored_itself_is_not_opened_a_second_time() {
    let mut r = three_chats_before_a_restart();
    // Windows Terminal stellt das Fenster von B1 selbst wieder her, samt Shell mit AGENT_SLOT.
    r.wt_agent("B1", 811);
    r.deck.tick(T0);
    r.deck.tick(T0 + START_DELAY_S);
    assert_eq!(window_names(&r), ["B3"], "B1 lebt schon");
    r.wt_agent("B3", 812);
    for i in 1..30 {
        r.deck.tick(T0 + START_DELAY_S + f64::from(i));
    }
    assert_eq!(window_names(&r), ["B3", "C2"]);
}

#[test]
fn a_working_chat_switching_between_thinking_and_a_tool_does_not_rewrite_the_snapshot() {
    let mut r = two_open_chats();
    assert_eq!(snapshot(&r)["chats"][0]["status"], "working");
    let file = r.deck.paths.app_dir.join(deck_core::restore::FILE);
    std::fs::remove_file(&file).unwrap();
    let transcript = r.deck.paths.app_dir.join("B1.jsonl").to_string_lossy().into_owned();
    let st = |status: &str| json!({"slot": "B1", "status": status, "ts": T0 + 1.0, "session_id": sid(1), "transcript": transcript});
    r.state("B1", st("thinking"));
    r.deck.tick(T0 + 1.0);
    r.state("B1", st("running"));
    r.deck.tick(T0 + 2.0);
    assert!(!file.exists(), "lief und läuft: nichts Neues fürs Abbild");
    r.state("B1", st("done"));
    r.deck.tick(T0 + 3.0);
    assert_eq!(snapshot(&r)["chats"][0]["status"], "idle");
}
