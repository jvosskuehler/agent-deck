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
    ChatModel { name: Some(name.into()), model_id: Some(id.into()), ctx_tokens: None }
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
fn a_chat_leaves_its_full_model_for_opus_and_opus_never_leaves() {
    let fable = chat("Fable 5.2", "claude-fable-5-2");
    assert_eq!(fallback(&fable, &limits("Fable", 99)), Some(Fallback { model: "opus".into(), limit: "Fable".into() }));
    assert_eq!(fallback(&fable, &limits("Fable", 97)), None);
    assert_eq!(fallback(&fable, &limits("Opus", 100)), None);
    assert_eq!(fallback(&chat("Opus 5.5", "claude-opus-5-5"), &limits("Opus", 100)), None);
    assert_eq!(fallback(&ChatModel::default(), &limits("Fable", 99)), None, "noch keine Meldung der Statuszeile");
}
