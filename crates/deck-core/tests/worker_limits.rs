//! Arbeiter am Limit: leeres Ergebnis nach dem Tod der Unteragenten, Halten ohne Ziel.

use deck_core::account_choice::{Choice, Standing};
use deck_core::claude::usage_live::{Live, Window};
use deck_core::worker::event::Event;
use deck_core::worker::progress::{Ending, Progress};
use deck_core::worker::rules::hold;

fn result(text: &str) -> Event {
    Event::Result { is_error: false, subtype: "success".into(), text: text.into() }
}

fn limit(five: i64) -> Event {
    Event::RateLimit(Live { ts: 0.0, session: Some(Window { percent: five, resets_at: Some(1.0) }), week: None })
}

fn run(events: &[Event]) -> Progress {
    let mut p = Progress::default();
    p.sent();
    for e in events {
        p.apply(e);
    }
    p
}

#[test]
fn an_empty_success_after_a_full_window_is_a_limit_not_a_finished_job() {
    let bg = |n| Event::Background { running: n };
    let died = run(&[bg(2), limit(99), limit(103), Event::TaskDone, bg(0), result("")]);
    assert_eq!(died.ending(), Ending::Retry, "Unteragenten am Limit gestorben: dieselbe Sitzung fortsetzen");
    assert_eq!(run(&[limit(95), result("")]).ending(), Ending::Done, "ohne volles Fenster zählt das leere Ergebnis");
    assert_eq!(run(&[limit(103), result("Fertig: alles grün")]).ending(), Ending::Done, "ein echter Text ist ein Ergebnis");
}

#[test]
fn an_empty_success_on_a_due_account_is_a_limit_too() {
    let p = run(&[result("  ")]);
    assert_eq!(p.ending_on(true), Ending::Retry);
    assert_eq!(p.ending_on(false), Ending::Done);
}

#[test]
fn a_restart_forgets_the_full_window_of_the_previous_process() {
    let mut p = run(&[limit(100)]);
    p.restarted();
    p.sent();
    p.apply(&result(""));
    assert_eq!(p.ending(), Ending::Done);
}

fn standing(session: i64, week: i64) -> Standing {
    Standing { session: Some(session), week: Some(week), week_resets_at: Some(1_800_000_000) }
}

#[test]
fn a_due_worker_without_a_target_holds_instead_of_running_to_a_hundred() {
    let choices = |other: Standing| {
        vec![Choice { id: "main", signed_in: true, standing: standing(91, 40) }, Choice { id: "a2", signed_in: true, standing: other }]
    };
    assert!(hold("main", &choices(standing(85, 40)), |_| true), "a2 hat selbst keine Luft");
    assert!(!hold("main", &choices(standing(10, 40)), |_| true), "a2 hat Luft: wechseln statt halten");
    let calm = vec![Choice { id: "main", signed_in: true, standing: standing(50, 40) }];
    assert!(!hold("main", &calm, |_| true));
}
