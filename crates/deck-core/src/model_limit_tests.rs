use super::*;
use crate::claude::usage::Limit;

const NOW: f64 = 1_000.0;

fn snap(model: &str, percent: i64, resets_at: Option<&str>) -> UsageSnapshot {
    let l = Limit { kind: "weekly_scoped".into(), model: Some(model.into()), percent: Some(percent), resets_at: resets_at.map(String::from), ..Limit::default() };
    UsageSnapshot { limits: vec![l], ..UsageSnapshot::default() }
}

fn limits(model: &str, percent: i64) -> ModelLimits {
    ModelLimits::of(Some(&snap(model, percent, None)), &[], NOW)
}

fn chat(name: &str, id: &str) -> ChatModel {
    ChatModel { name: Some(name.into()), model_id: Some(id.into()), ctx_tokens: None, ts: NOW - 5.0 }
}

#[test]
fn a_model_limit_counts_only_for_chats_driving_that_model() {
    let l = limits("Fable", 99);
    assert_eq!(l.due_for("Fable 5.2"), Some("Fable"));
    assert_eq!(l.due_for("fable 5.2 (1M context)"), Some("Fable"), "ohne Groß/Klein");
    assert_eq!(l.due_for("Opus 5.5"), None);
    assert!(l.room_for("Opus 5.5"));
}

#[test]
fn due_from_98_room_below_90_and_nothing_in_between() {
    for (p, due, room) in [(97, false, false), (98, true, false), (89, false, true), (90, false, false)] {
        let l = limits("Fable", p);
        assert_eq!((l.due_for("Fable 5.2").is_some(), l.room_for("Fable 5.2")), (due, room), "{p} %");
    }
}

#[test]
fn a_limit_behind_its_reset_or_missing_is_never_due_and_leaves_room() {
    let past = ModelLimits::of(Some(&snap("Fable", 100, Some("1970-01-01T00:00:01Z"))), &[], NOW);
    assert_eq!(past.due_for("Fable 5.2"), None);
    assert!(past.room_for("Fable 5.2"));
    assert!(ModelLimits::default().room_for("Fable 5.2"));
}

#[test]
fn a_chat_stopped_at_the_model_limit_makes_the_account_due_before_the_poller() {
    let l = ModelLimits::of(Some(&snap("Fable", 50, None)), &["Fable".into()], NOW);
    assert_eq!(l.due_for("Fable 5.2"), Some("Fable"));
    assert!(!l.room_for("Fable 5.2"));
}

#[test]
fn workers_match_the_model_flag_in_both_directions() {
    assert!(matches_either("fable", "Fable"));
    assert!(matches_either("claude-fable-5-2", "Fable"));
    assert!(!matches_either("opus", "Fable"));
    assert!(!matches_either("", "Fable"));
}

#[test]
fn the_fallback_keeps_a_big_context_window() {
    assert_eq!(fallback_model(Some("claude-fable-5-2"), None), "opus");
    assert_eq!(fallback_model(Some("claude-fable-5-2[1m]"), None), "opus[1m]");
    assert_eq!(fallback_model(Some("claude-fable-5-2"), Some(250_000.0)), "opus[1m]");
}

#[test]
fn a_full_model_on_this_account_falls_back_and_remembers_the_wanted_model() {
    let step = in_place(&chat("Fable 5.2", "claude-fable-5-2"), None, &limits("Fable", 99), NOW);
    let memo = SlotModel { model_id: Some("claude-fable-5-2".into()), name: "Fable 5.2".into(), at: NOW };
    assert_eq!(step, ModelStep::Fallback { model: "opus".into(), limit: "Fable".into(), memo });
}

#[test]
fn opus_never_falls_back() {
    assert_eq!(in_place(&chat("Opus 5.5", "claude-opus-5-5"), None, &limits("Opus", 100), NOW), ModelStep::Stay);
    assert_eq!(in_place(&chat("Fable 5.2", "claude-fable-5-2"), None, &limits("Opus", 100), NOW), ModelStep::Stay);
}

#[test]
fn a_falling_back_chat_returns_once_its_account_has_room_again() {
    let memo = SlotModel { model_id: Some("claude-fable-5-2".into()), name: "Fable 5.2".into(), at: NOW };
    let opus = chat("Opus 5.5", "opus");
    assert_eq!(in_place(&opus, Some(&memo), &limits("Fable", 95), NOW), ModelStep::Stay, "unter 98 %, aber noch keine Luft");
    assert_eq!(in_place(&opus, Some(&memo), &limits("Fable", 10), NOW), ModelStep::Return { model: Some("claude-fable-5-2".into()) });
}

#[test]
fn the_memo_goes_once_the_chat_reports_another_model_after_falling_back() {
    let memo = SlotModel { model_id: None, name: "Fable 5.2".into(), at: NOW };
    let stale = chat("Sonnet 5", "sonnet");
    assert_eq!(in_place(&stale, Some(&memo), &limits("Fable", 99), NOW), ModelStep::Stay, "Meldung von vor dem Ausweichen");
    let fresh = ChatModel { ts: NOW + 20.0, ..stale };
    assert_eq!(in_place(&fresh, Some(&memo), &limits("Fable", 99), NOW + 20.0), ModelStep::Forget);
}

#[test]
fn a_move_takes_the_wanted_model_along_when_the_target_has_room() {
    let memo = SlotModel { model_id: Some("claude-fable-5-2".into()), name: "Fable 5.2".into(), at: NOW };
    let opus = chat("Opus 5.5", "opus");
    assert_eq!(on_move(&opus, Some(&memo), &limits("Fable", 20), NOW), ModelStep::Return { model: Some("claude-fable-5-2".into()) });
    assert_eq!(on_move(&opus, Some(&memo), &limits("Fable", 99), NOW), ModelStep::Stay);
    assert!(matches!(on_move(&chat("Fable 5.2", "claude-fable-5-2"), None, &limits("Fable", 99), NOW), ModelStep::Fallback { .. }));
}

#[test]
fn the_memo_survives_a_round_trip_through_json() {
    let memo = SlotModel { model_id: Some("claude-fable-5-2[1m]".into()), name: "Fable 5.2 (1M context)".into(), at: NOW };
    let back: SlotModel = serde_json::from_value(serde_json::to_value(&memo).unwrap()).unwrap();
    assert_eq!(back, memo);
    let loose: SlotModel = serde_json::from_value(serde_json::json!({"name": "Fable 5.2"})).unwrap();
    assert_eq!((loose.model_id, loose.at), (None, 0.0), "fehlende Felder sind kein Fehler");
}

#[test]
fn the_brake_allows_one_restart_per_ten_minutes_and_gives_up_after_two_in_half_an_hour() {
    let mut b = RestartBrake::default();
    let key = brake_key("main", &limits("Fable", 99));
    assert_eq!(b.check(&key, NOW), Brake::Go);
    b.note(NOW);
    assert_eq!(b.check(&key, NOW + 2.0), Brake::Wait, "gleich danach nicht noch einmal");
    assert_eq!(b.check(&key, NOW + RESTART_GAP_S), Brake::Go);
    b.note(NOW + RESTART_GAP_S);
    assert_eq!(b.check(&key, NOW + 2.0 * RESTART_GAP_S), Brake::GaveUp, "zwei in 30 Minuten: aufgeben");
    assert_eq!(b.check(&key, NOW + 2.0 * RESTART_GAP_S + 5.0), Brake::Held, "nur einmal melden");
}

#[test]
fn the_brake_starts_over_when_account_or_usage_change() {
    let mut b = RestartBrake::default();
    let full = brake_key("main", &limits("Fable", 99));
    for t in [0.0, RESTART_GAP_S] {
        b.check(&full, NOW + t);
        b.note(NOW + t);
    }
    assert_eq!(b.check(&full, NOW + 2.0 * RESTART_GAP_S), Brake::GaveUp);
    assert_eq!(b.check(&brake_key("main", &limits("Fable", 10)), NOW + 2.0 * RESTART_GAP_S + 1.0), Brake::Go, "neue Zahlen");
    let mut c = RestartBrake::default();
    for t in [0.0, RESTART_GAP_S] {
        c.check(&full, NOW + t);
        c.note(NOW + t);
    }
    c.check(&full, NOW + 2.0 * RESTART_GAP_S);
    assert_eq!(c.check(&brake_key("a2", &limits("Fable", 99)), NOW + 2.0 * RESTART_GAP_S + 1.0), Brake::Go, "anderes Konto");
    assert_eq!(b.check(&full, NOW + 4.0 * RESTART_GAP_S), Brake::Go, "alte Neustarts verfallen nach 30 Minuten");
}
