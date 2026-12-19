//! Das Wochenlimit eines einzelnen Modells (`model_fallback.rs`): Standard wechseln, auf Opus
//! ausweichen, zurückkehren. Alles gegen Attrappen.

use std::fs;

use deck_core::account_settle::{DUE_REPLY_WAIT_S, SETTLE_S};
use deck_core::accounts::MAIN;
use deck_core::bind_store::BindStore;
use deck_core::claude::usage::{Limit, UsageSnapshot};
use deck_core::model_limit::SlotModel;
use serde_json::json;

use crate::tests::Rig;
use crate::tests_accounts::{agent, killed, three_accounts, tile};

const SID: &str = "f9cc922b-c282-46f1-afa7-97d71d17b0b9";
const T0: f64 = 5_000.0;
const FABLE: (&str, &str) = ("Fable 5.2", "claude-fable-5-2");

/// Session bei 10 %, das Wochenlimit des Modells „Fable“ bei `fable` %.
fn fable(fable: i64) -> UsageSnapshot {
    let session = Limit { kind: "session".into(), group: "session".into(), percent: Some(10), ..Limit::default() };
    let scoped = Limit { kind: "weekly_scoped".into(), group: "weekly".into(), model: Some("Fable".into()), percent: Some(fable), ..Limit::default() };
    UsageSnapshot { state: "ok".into(), limits: vec![session, scoped], ..UsageSnapshot::default() }
}

fn usage(r: &mut Rig, main: i64, a2: i64, a3: i64) {
    for (id, p) in [(MAIN, main), ("a2", a2), ("a3", a3)] {
        r.deck.services.test_usage.insert(id.into(), fable(p));
    }
}

/// Die Statuszeile des Slots meldet dieses Modell.
fn runs(r: &Rig, slot: &str, (name, id): (&str, &str)) {
    let live = json!({"model": name, "model_id": id, "ctx_tokens": 40_000, "ts": T0 - 20.0});
    fs::write(r.deck.paths.state_dir.join(format!("{slot}.live.json")), live.to_string()).unwrap();
}

fn model_arg(r: &Rig) -> Option<String> {
    let args = r.last_claude_args();
    args.windows(2).find(|w| w[0] == "--model").map(|w| w[1].clone())
}

fn memo() -> SlotModel {
    SlotModel { model_id: Some(FABLE.1.into()), name: FABLE.0.into(), at: T0 - 100.0 }
}

#[test]
fn a_full_model_limit_moves_the_default_to_an_account_with_room_for_that_model() {
    let mut r = three_accounts();
    agent(&r, "B4", 40, "idle");
    runs(&r, "B4", FABLE);
    usage(&mut r, 99, 99, 10);
    r.deck.tick(T0);
    assert_eq!(r.deck.store.settings["default_account"], "a3", "a2 käme sonst zuerst, hat aber kein Fable mehr");
    r.deck.tick(T0 + SETTLE_S + 1.0);
    assert_eq!(killed(&r), vec![40]);
    assert_eq!(model_arg(&r).as_deref(), Some(FABLE.1), "er behält sein Modell");
    assert!(r.deck.store.slot_models.is_empty());
}

#[test]
fn without_an_account_with_room_for_the_model_the_chat_goes_on_with_opus_on_the_same_account() {
    let mut r = three_accounts();
    agent(&r, "B4", 40, "idle");
    runs(&r, "B4", FABLE);
    usage(&mut r, 99, 99, 95);
    r.deck.tick(T0);
    assert!(!r.deck.store.settings.contains_key("default_account"));
    assert_eq!(killed(&r), vec![40], "ruhender Chat: sofort");
    let args = r.last_claude_args();
    assert_eq!(&args[..2], ["--resume", SID]);
    assert_eq!(model_arg(&r).as_deref(), Some("opus"));
    assert_eq!(r.deck.store.slot_accounts.get("B4"), None, "er bleibt auf dem Hauptkonto");
    let t = tile(&r.deck.tick(T0 + 1.0), "B4");
    assert_eq!(t.status_label, "wechselt zu Opus");
    let reloaded = BindStore::load(&r.deck.paths.app_dir);
    let kept = reloaded.slot_models.get("B4").expect("Merker übersteht den Neustart des Decks");
    assert_eq!((kept.model_id.as_deref(), kept.name.as_str()), (Some(FABLE.1), FABLE.0));
}

#[test]
fn a_chat_with_the_big_context_window_falls_back_to_opus_with_the_big_window() {
    let mut r = three_accounts();
    agent(&r, "B4", 40, "idle");
    runs(&r, "B4", ("Fable 5.2 (1M context)", "claude-fable-5-2[1m]"));
    usage(&mut r, 100, 100, 100);
    r.deck.tick(T0);
    assert_eq!(model_arg(&r).as_deref(), Some("opus[1m]"));
}

#[test]
fn a_chat_on_opus_is_left_alone_by_a_full_fable_limit() {
    let mut r = three_accounts();
    agent(&r, "B4", 40, "idle");
    runs(&r, "B4", ("Opus 5.5", "claude-opus-5-5"));
    usage(&mut r, 100, 100, 100);
    for t in [0.0, SETTLE_S + 1.0, 100.0] {
        r.deck.tick(T0 + t);
    }
    assert!(killed(&r).is_empty());
    assert!(!r.deck.store.settings.contains_key("default_account"), "kein Chat fährt Fable");
}

#[test]
fn a_move_to_an_account_with_room_brings_the_wanted_model_back_and_drops_the_memo() {
    let mut r = three_accounts();
    agent(&r, "B4", 40, "idle");
    runs(&r, "B4", ("Opus 5.5", "opus"));
    r.deck.store.set_slot_model("B4", Some(memo()));
    usage(&mut r, 99, 10, 99);
    r.deck.tick(T0);
    assert_eq!(r.deck.store.settings["default_account"], "a2", "es zählt das gewünschte Modell, nicht Opus");
    r.deck.tick(T0 + SETTLE_S + 1.0);
    assert_eq!(killed(&r), vec![40], "ein einziger Neustart");
    assert_eq!(model_arg(&r).as_deref(), Some(FABLE.1));
    assert!(r.deck.store.slot_models.is_empty());
}

#[test]
fn after_a_reset_on_the_same_account_the_chat_returns_but_never_in_the_middle_of_a_reply() {
    let mut r = three_accounts();
    agent(&r, "B4", 40, "running");
    let prompt = json!({"type": "user", "isSidechain": false, "message": {"role": "user", "content": "Los"}});
    let answer = json!({"type": "assistant", "isSidechain": false, "message": {"role": "assistant", "stop_reason": "tool_use", "content": []}});
    fs::write(r.deck.paths.app_dir.join("B4.jsonl"), format!("{prompt}\n{answer}\n")).unwrap();
    runs(&r, "B4", ("Opus 5.5", "opus"));
    r.deck.store.set_slot_model("B4", Some(memo()));
    usage(&mut r, 50, 95, 95);
    for t in [0.0, 30.0, DUE_REPLY_WAIT_S + 1.0, 200.0] {
        r.deck.tick(T0 + t);
    }
    assert!(killed(&r).is_empty(), "die Antwort läuft: kein Unterbrechen");
    agent(&r, "B4", 40, "idle");
    r.deck.tick(T0 + 201.0);
    assert_eq!(killed(&r), vec![40]);
    assert_eq!(model_arg(&r).as_deref(), Some(FABLE.1));
    assert!(r.deck.store.slot_models.is_empty());
}

#[test]
fn a_chat_stopped_at_its_model_limit_falls_back_at_once_even_while_the_poller_says_less() {
    let mut r = three_accounts();
    agent(&r, "B4", 40, "thinking");
    runs(&r, "B4", FABLE);
    let prompt = json!({"type": "user", "isSidechain": false, "timestamp": "1970-01-01T01:23:10.500Z", "message": {"role": "user", "content": "Weiter"}});
    let error = json!({"type": "assistant", "isSidechain": false, "timestamp": "1970-01-01T01:23:15.000Z", "isApiErrorMessage": true, "error": "rate_limit",
        "message": {"role": "assistant", "content": [{"type": "text", "text": "You've hit your Fable limit · resets 3am"}]}});
    fs::write(r.deck.paths.app_dir.join("B4.jsonl"), format!("{prompt}\n{error}\n")).unwrap();
    usage(&mut r, 50, 95, 95);
    r.deck.tick(T0);
    assert_eq!(killed(&r), vec![40]);
    assert_eq!(model_arg(&r).as_deref(), Some("opus"));
    let nudge = deck_core::account_rules::model_restart_prompt(true, r.deck.lang);
    assert_eq!(r.last_claude_args().last().map(String::as_str), Some(nudge));
}

#[test]
fn a_running_reply_is_cut_for_the_fallback_only_after_the_wait_and_hears_it_stayed_on_its_account() {
    let mut r = three_accounts();
    agent(&r, "B4", 40, "running");
    let prompt = json!({"type": "user", "isSidechain": false, "message": {"role": "user", "content": "Los"}});
    let answer = json!({"type": "assistant", "isSidechain": false, "message": {"role": "assistant", "stop_reason": "tool_use", "content": []}});
    fs::write(r.deck.paths.app_dir.join("B4.jsonl"), format!("{prompt}\n{answer}\n")).unwrap();
    runs(&r, "B4", FABLE);
    usage(&mut r, 99, 99, 99);
    for t in [0.0, 30.0] {
        r.deck.tick(T0 + t);
    }
    assert!(killed(&r).is_empty(), "die Antwort darf noch laufen");
    r.deck.tick(T0 + DUE_REPLY_WAIT_S + 1.0);
    assert_eq!(killed(&r), vec![40]);
    assert_eq!(model_arg(&r).as_deref(), Some("opus"));
    let nudge = deck_core::account_rules::model_restart_prompt(false, r.deck.lang);
    assert_eq!(r.last_claude_args().last().map(String::as_str), Some(nudge), "kein Wort von einem anderen Konto");
}

#[test]
fn a_chat_that_keeps_reporting_the_full_model_is_restarted_at_most_once_per_ten_minutes_and_then_left_alone() {
    let mut r = three_accounts();
    agent(&r, "B4", 40, "idle");
    runs(&r, "B4", FABLE);
    usage(&mut r, 99, 99, 99);
    let gap = deck_core::model_limit::RESTART_GAP_S;
    r.deck.tick(T0);
    restart_as(&mut r, 41);
    r.deck.tick(T0 + 10.0);
    assert_eq!(killed(&r), vec![40], "die Statuszeile sagt weiter Fable: nicht gleich noch einmal");
    r.deck.tick(T0 + gap + 1.0);
    assert_eq!(killed(&r), vec![40, 41]);
    restart_as(&mut r, 42);
    for t in [2.0 * gap + 2.0, 3.0 * gap, 5.0 * gap] {
        r.deck.tick(T0 + t);
    }
    assert_eq!(killed(&r), vec![40, 41], "zwei Neustarts in 30 Minuten: aufgegeben, solange Konto und Zahlen bleiben");
}

/// Der Neustart ist durch: neue Shell, die Statuszeile meldet wieder das volle Modell.
fn restart_as(r: &mut Rig, pid: u32) {
    r.deck.acc.moves.clear();
    r.deck.wt.finish_restart("B4");
    agent(r, "B4", pid, "idle");
    runs(r, "B4", FABLE);
}
