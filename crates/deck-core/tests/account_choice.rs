//! Wann gewechselt wird, welches Konto drankommt, und dass der frischere Wert zählt.

use deck_core::account_choice::{Choice, Standing, target, target_with_models};
use deck_core::claude::usage::{Limit, UsageSnapshot};
use deck_core::claude::usage::usage_view;
use deck_core::claude::usage_live::{self, Live, Window, freshen};
use deck_core::i18n::Lang;
use serde_json::json;

const NOW: f64 = 1_797_600_000.0;
const HOUR: i64 = 3600;

fn standing(session: Option<i64>, week: Option<i64>, week_ends_in_h: Option<i64>) -> Standing {
    Standing { session, week, week_resets_at: week_ends_in_h.map(|h| NOW as i64 + h * HOUR) }
}

fn choice(id: &'static str, s: Standing) -> Choice<'static> {
    Choice { id, signed_in: true, standing: s }
}

fn snap(ts: f64, session: Option<i64>, week: Option<i64>, week_reset: &str) -> UsageSnapshot {
    let lim = |kind: &str, group: &str, p: Option<i64>, reset: Option<&str>| Limit {
        kind: kind.into(),
        group: group.into(),
        label: String::new(),
        model: None,
        percent: p,
        severity: String::new(),
        resets_at: reset.map(String::from),
        active: false,
        stale: false,
    };
    UsageSnapshot {
        state: "ok".into(),
        session_percent: session,
        session_severity: String::new(),
        session_resets_at: None,
        limits: vec![lim("session", "session", session, None), lim("weekly_all", "weekly", week, Some(week_reset))],
        error: None,
        ts: Some(ts),
        account: None,
    }
}

#[test]
fn a_switch_is_due_shortly_before_full_in_either_window() {
    assert!(!standing(Some(97), Some(97), None).due());
    assert!(standing(Some(98), Some(10), None).due());
    assert!(standing(Some(10), Some(98), None).due());
    assert!(!standing(None, None, None).due());
}

#[test]
fn the_account_whose_week_ends_first_wins() {
    let list = [choice("main", standing(Some(99), Some(50), Some(40))), choice("a2", standing(Some(10), Some(20), Some(90))), choice("uke", standing(Some(30), Some(60), Some(12)))];
    assert_eq!(target(&list, Some("main")), Some("uke"));
}

#[test]
fn an_account_without_room_in_the_five_hour_window_is_skipped() {
    let list = [choice("a2", standing(Some(80), Some(20), Some(5))), choice("uke", standing(Some(79), Some(20), Some(50)))];
    assert_eq!(target(&list, Some("main")), Some("uke"));
}

#[test]
fn an_account_without_room_in_the_week_is_skipped_even_if_its_week_ends_first() {
    let list = [choice("a2", standing(Some(0), Some(90), Some(2))), choice("uke", standing(Some(0), Some(89), Some(100)))];
    assert_eq!(target(&list, Some("main")), Some("uke"));
}

#[test]
fn no_account_with_room_means_no_switch() {
    let list = [choice("main", standing(Some(99), Some(50), Some(5))), choice("a2", standing(Some(85), Some(20), Some(5))), choice("uke", standing(Some(0), Some(95), Some(5)))];
    assert_eq!(target(&list, Some("main")), None);
}

#[test]
fn the_account_being_left_never_proposes_itself_but_may_be_chosen_for_a_start() {
    let list = [choice("main", standing(Some(10), Some(10), Some(5))), choice("a2", standing(Some(10), Some(10), Some(50)))];
    assert_eq!(target(&list, Some("main")), Some("a2"));
    assert_eq!(target(&list, None), Some("main"));
}

#[test]
fn a_signed_out_account_is_never_chosen() {
    let mut out = choice("a2", standing(Some(0), Some(0), Some(1)));
    out.signed_in = false;
    assert_eq!(target(&[out, choice("uke", standing(Some(50), Some(50), Some(90)))], Some("main")), Some("uke"));
}

#[test]
fn an_account_without_a_running_week_comes_after_those_with_one() {
    let list = [choice("a2", standing(None, None, None)), choice("uke", standing(Some(50), Some(50), Some(90)))];
    assert_eq!(target(&list, Some("main")), Some("uke"));
    assert_eq!(target(&list[..1], Some("main")), Some("a2"));
}

#[test]
fn with_the_same_week_end_the_less_loaded_account_wins_then_the_order_of_the_list() {
    let list = [choice("a2", standing(Some(60), Some(20), Some(24))), choice("uke", standing(Some(30), Some(20), Some(24))), choice("a4", standing(Some(30), Some(20), Some(24)))];
    assert_eq!(target(&list, Some("main")), Some("uke"));
}

#[test]
fn the_value_from_the_last_answer_beats_an_older_poll() {
    let polled = snap(NOW - 600.0, Some(40), Some(50), "2026-12-25T00:00:00+00:00");
    let live = Live { ts: NOW - 5.0, session: Some(Window { percent: 98, resets_at: Some(NOW + 3600.0) }), week: Some(Window { percent: 61, resets_at: Some(NOW + 86_400.0) }) };
    let s = Standing::of(Some(&polled), Some(&live), NOW);
    assert_eq!((s.session, s.week, s.week_resets_at), (Some(98), Some(61), Some(NOW as i64 + 86_400)));
    assert!(s.due());
}

#[test]
fn a_poll_newer_than_the_last_answer_wins() {
    let polled = snap(NOW - 5.0, Some(40), Some(50), "2026-12-25T00:00:00+00:00");
    let live = Live { ts: NOW - 600.0, session: Some(Window { percent: 98, resets_at: None }), week: None };
    assert_eq!(Standing::of(Some(&polled), Some(&live), NOW).session, Some(40));
}

#[test]
fn a_live_window_behind_its_reset_is_no_number_and_the_poll_fills_in() {
    let polled = snap(NOW - 900.0, Some(40), Some(50), "2026-12-25T00:00:00+00:00");
    let live = Live { ts: NOW - 60.0, session: Some(Window { percent: 99, resets_at: Some(NOW - 1.0) }), week: None };
    let s = Standing::of(Some(&polled), Some(&live), NOW);
    assert_eq!((s.session, s.week), (Some(40), Some(50)));
}

#[test]
fn without_a_poll_the_last_answer_stands_alone() {
    let live = Live { ts: NOW, session: Some(Window { percent: 12, resets_at: None }), week: None };
    assert_eq!(Standing::of(None, Some(&live), NOW), Standing { session: Some(12), week: None, week_resets_at: None });
    assert_eq!(Standing::of(None, None, NOW), Standing::default());
}

#[test]
fn the_status_line_format_is_read() {
    let v = json!({"five_hour": {"used_percentage": 38, "resets_at": 1_797_640_800}, "seven_day": {"used_percentage": 66.4, "resets_at": 1_797_940_800}});
    let live = Live::from_statusline(&v, NOW).unwrap();
    assert_eq!(live.session, Some(Window { percent: 38, resets_at: Some(1_797_640_800.0) }));
    assert_eq!(live.week.unwrap().percent, 66);
    assert_eq!(Live::from_statusline(&json!({}), NOW), None);
}

#[test]
fn the_rate_limit_event_format_is_read() {
    let v = json!({"status": "allowed", "unifiedWindows": {"five_hour": {"utilization": 0.34, "resetsAt": 1_797_640_800}, "seven_day": {"utilization": 0.66, "resetsAt": 1_797_940_800}}});
    let live = Live::from_event(&v, NOW).unwrap();
    assert_eq!((live.session.unwrap().percent, live.week.unwrap().percent), (34, 66));
    assert_eq!(Live::from_event(&json!({"status": "allowed"}), NOW), None);
}

#[test]
fn the_file_keeps_a_window_the_new_answer_does_not_name_and_never_goes_back_in_time() {
    let dir = std::env::temp_dir().join(format!("deck-usage-live-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let week = Window { percent: 66, resets_at: Some(NOW + 86_400.0) };
    usage_live::write(&dir, "a2", Live { ts: NOW, session: Some(Window { percent: 30, resets_at: None }), week: Some(week) }).unwrap();
    usage_live::write(&dir, "a2", Live { ts: NOW + 10.0, session: Some(Window { percent: 31, resets_at: None }), week: None }).unwrap();
    usage_live::write(&dir, "a2", Live { ts: NOW - 10.0, session: Some(Window { percent: 5, resets_at: None }), week: None }).unwrap();
    let back = usage_live::read(&dir, "a2").unwrap();
    assert_eq!((back.ts, back.session.unwrap().percent, back.week), (NOW + 10.0, 31, Some(week)));
    assert_eq!(usage_live::read(&dir, "uke"), None);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_display_shows_the_fresher_numbers_the_deck_decides_on() {
    let polled = snap(NOW - 600.0, Some(40), Some(50), "2026-12-25T00:00:00+00:00");
    let live = Live { ts: NOW - 5.0, session: Some(Window { percent: 98, resets_at: Some(NOW + 3600.0) }), week: Some(Window { percent: 61, resets_at: Some(NOW + 86_400.0) }) };
    let fresh = freshen(&polled, &live, NOW);
    assert_eq!((fresh.session_percent, fresh.ts), (Some(98), Some(NOW - 5.0)));
    assert_eq!(Standing::of(Some(&fresh), None, NOW), Standing::of(Some(&polled), Some(&live), NOW));
    let view = usage_view(&fresh, NOW, Lang::German);
    assert_eq!(view.primary.iter().map(|l| l.percent).collect::<Vec<_>>(), [Some(98.0), Some(61.0)]);
}

#[test]
fn an_older_answer_or_a_window_behind_its_reset_leaves_the_poll_as_it_is() {
    let polled = snap(NOW - 5.0, Some(40), Some(50), "2026-12-25T00:00:00+00:00");
    let old = Live { ts: NOW - 600.0, session: Some(Window { percent: 98, resets_at: None }), week: None };
    assert_eq!(freshen(&polled, &old, NOW), polled);
    let older_poll = snap(NOW - 900.0, Some(40), Some(50), "2026-12-25T00:00:00+00:00");
    let expired = Live { ts: NOW - 60.0, session: Some(Window { percent: 99, resets_at: Some(NOW - 1.0) }), week: None };
    assert_eq!(freshen(&older_poll, &expired, NOW), older_poll);
}

#[test]
fn a_target_with_room_for_the_wanted_models_is_preferred_over_an_earlier_week_end() {
    let c = [choice("main", standing(Some(99), None, None)), choice("a2", standing(Some(10), Some(10), Some(5))), choice("a3", standing(Some(10), Some(10), Some(50)))];
    let room = |id: &str| id != "a2";
    assert_eq!(target(&c, Some("main")), Some("a2"));
    assert_eq!(target_with_models(&c, Some("main"), room, true), Some("a3"));
}

#[test]
fn without_model_room_anywhere_only_the_plain_switch_still_goes() {
    let c = [choice("main", standing(Some(99), None, None)), choice("a2", standing(Some(10), Some(10), Some(5)))];
    assert_eq!(target_with_models(&c, Some("main"), |_| false, false), Some("a2"), "normales Limit geht vor");
    assert_eq!(target_with_models(&c, Some("main"), |_| false, true), None, "nur wegen des Modells: kein Ziel ohne Luft dafür");
}
