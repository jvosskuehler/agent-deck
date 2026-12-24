//! Wechsel kurz vor voll (`deck_core::account_choice`): der frischere Stand aus der letzten
//! Antwort zählt, eine laufende Antwort auf einem fälligen Konto wartet höchstens
//! `DUE_REPLY_WAIT_S`, ohne Konto mit Luft wechselt nichts. Alles gegen Attrappen.

use std::fs;

use deck_core::account_settle::{DUE_REPLY_WAIT_S, SETTLE_S};
use deck_core::accounts::MAIN;
use deck_core::claude::usage_live::{self, Live, Window};
use serde_json::json;

use crate::tests::Rig;
use crate::tests_accounts::{agent, entry, full, killed, three_accounts};

const SID: &str = "f9cc922b-c282-46f1-afa7-97d71d17b0b9";
const T0: f64 = 5_000.0;

/// Das Transcript endet mit einer Antwort des Chats: `tool_use` = er arbeitet selbst weiter,
/// `end_turn` = er ist fertig, und nur noch Unteragenten melden Arbeit.
fn reply(r: &Rig, slot: &str, stop_reason: &str) {
    let prompt = json!({"type": "user", "isSidechain": false, "message": {"role": "user", "content": "Los"}});
    let answer = json!({"type": "assistant", "isSidechain": false, "message": {"role": "assistant", "stop_reason": stop_reason, "content": [{"type": "text", "text": "Mache"}]}});
    fs::write(r.deck.paths.app_dir.join(format!("{slot}.jsonl")), format!("{prompt}\n{answer}\n")).unwrap();
}

/// Die Statuszeile hat für `account` zuletzt `session` Prozent gesehen.
fn live(r: &Rig, account: &str, session: i64, ts: f64) {
    let l = Live { ts, session: Some(Window { percent: session, resets_at: None }), week: None };
    usage_live::write(&r.deck.paths.state_dir, account, l).unwrap();
}

#[test]
fn a_running_reply_on_a_due_account_is_cut_after_a_minute_and_nudged_to_go_on() {
    let mut r = three_accounts();
    agent(&r, "B4", 40, "running");
    reply(&r, "B4", "tool_use");
    r.deck.services.test_usage.insert(MAIN.into(), full(98));
    r.deck.services.test_usage.insert("a2".into(), full(40));
    r.deck.services.test_usage.insert("a3".into(), full(85));
    r.deck.tick(T0);
    assert_eq!(r.deck.store.settings["default_account"], "a2");
    r.deck.tick(T0 + SETTLE_S + 1.0);
    r.deck.tick(T0 + DUE_REPLY_WAIT_S - 1.0);
    assert!(killed(&r).is_empty(), "eine Minute darf die Antwort noch fertig werden");
    r.deck.tick(T0 + DUE_REPLY_WAIT_S + 0.5);
    assert_eq!(killed(&r), vec![40]);
    let args = r.last_claude_args();
    assert_eq!(&args[..2], ["--resume", SID]);
    let nudge = deck_core::account_rules::after_cut_prompt(r.deck.lang);
    assert_eq!(args.last().map(String::as_str), Some(nudge));
    assert_eq!(r.deck.store.slot_accounts.get("B4"), Some(&entry("a2", false, None)));
}

#[test]
fn the_figure_from_the_last_answer_makes_an_account_due_before_the_poller_sees_it() {
    let mut r = three_accounts();
    agent(&r, "B4", 40, "running");
    reply(&r, "B4", "end_turn");
    r.deck.services.test_usage.insert(MAIN.into(), full(50));
    r.deck.services.test_usage.insert("a2".into(), full(40));
    r.deck.services.test_usage.insert("a3".into(), full(85));
    live(&r, MAIN, 98, T0 - 1.0);
    r.deck.tick(T0);
    assert_eq!(r.deck.store.settings["default_account"], "a2", "der Poller sagt 50 %, die letzte Antwort 98 %");
    r.deck.tick(T0 + SETTLE_S + 0.1);
    assert_eq!(killed(&r), vec![40], "nur noch Unteragenten: kein Warten");
    let nudge = deck_core::account_rules::after_helpers_prompt(r.deck.lang);
    assert_eq!(r.last_claude_args().last().map(String::as_str), Some(nudge));
}

#[test]
fn a_reply_on_an_account_with_room_is_never_cut() {
    let mut r = three_accounts();
    agent(&r, "B4", 40, "running");
    reply(&r, "B4", "tool_use");
    r.deck.services.test_usage.insert(MAIN.into(), full(97));
    r.deck.tick(T0);
    r.deck.set_default_account("a2").unwrap();
    for t in [1.0, 30.0, 61.0, 200.0] {
        r.deck.tick(T0 + t);
    }
    assert!(killed(&r).is_empty(), "97 % ist nicht fällig: die Antwort wird fertig");
}

#[test]
fn without_an_account_with_room_nothing_switches() {
    let mut r = three_accounts();
    agent(&r, "B4", 40, "idle");
    r.deck.services.test_usage.insert(MAIN.into(), full(99));
    r.deck.services.test_usage.insert("a2".into(), full(80));
    r.deck.services.test_usage.insert("a3".into(), full(92));
    for t in [0.0, SETTLE_S + 1.0, 100.0] {
        r.deck.tick(T0 + t);
    }
    assert!(!r.deck.store.settings.contains_key("default_account"));
    assert!(killed(&r).is_empty());
}
