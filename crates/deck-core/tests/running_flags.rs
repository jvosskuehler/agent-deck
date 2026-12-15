//! slot_state::with_running_flags: Modell und Effort aus der statusLine schlagen die Hooks.

use deck_core::slot_state::{SlotState, with_running_flags};
use serde_json::{Value, json};

fn obj(v: Value) -> SlotState {
    v.as_object().cloned().unwrap()
}

#[test]
fn the_status_line_wins_over_the_hook_effort_and_adds_the_model() {
    let st = obj(json!({"session_id": "s", "effort": "high", "mode": "plan"}));
    let live = obj(json!({"model": "Opus 5.5 (1M context)", "model_id": "claude-opus-5-5[1m]", "effort": "xhigh"}));
    let out = with_running_flags(Some(&st), Some(&live)).unwrap();
    assert_eq!(Value::Object(out), json!({"session_id": "s", "effort": "xhigh", "mode": "plan", "model": "claude-opus-5-5[1m]"}));
}

#[test]
fn without_status_line_values_the_hook_state_stays() {
    let st = obj(json!({"effort": "high"}));
    let live = obj(json!({"model_id": null, "effort": " "}));
    assert_eq!(with_running_flags(Some(&st), Some(&live)), Some(st.clone()));
    assert_eq!(with_running_flags(Some(&st), None), Some(st));
    assert_eq!(with_running_flags(None, None), None);
    assert_eq!(with_running_flags(None, Some(&live)), None);
}

#[test]
fn the_default_model_stays_for_the_same_family_so_the_large_window_stays() {
    use deck_core::agent_flags::resume_model;
    let r = |run: Option<&str>, def: Option<&str>| resume_model(run, def);
    assert_eq!(r(Some("claude-opus-5-5"), Some("opus[1m]")).as_deref(), Some("opus[1m]"));
    assert_eq!(r(Some("claude-opus-5-5"), Some("claude-opus-5-5[1m]")).as_deref(), Some("claude-opus-5-5[1m]"));
    assert_eq!(r(Some("claude-fable-5-2"), Some("opus[1m]")).as_deref(), Some("claude-fable-5-2"));
    assert_eq!(r(Some("claude-sonnet-5-5"), None).as_deref(), Some("claude-sonnet-5-5"));
    assert_eq!(r(None, Some("opus[1m]")).as_deref(), Some("opus[1m]"));
    assert_eq!(r(Some(" "), None), None);
}
