//! Arbeiter ohne Fenster: Ereignisse, Rundenstand, Wechsel-, Neustart- und Warteregeln,
//! Befehlszeile und Zustandsdatei.

use std::collections::HashMap;

use deck_core::account_choice::{Choice, Standing};
use deck_core::worker::args::{Command, LimitChange, PromptSource, Spec, claude_args, parse, user_line, valid_name};
use deck_core::worker::event::{Event, parse as parse_event};
use deck_core::worker::progress::{Ending, Progress};
use deck_core::worker::record::{Owner, Phase, Proc, WorkerRecord};
use deck_core::claude::usage_live::{Live, Window};
use deck_core::worker::limits::{Limits, WeekLimit};
use deck_core::worker::rules::{LEFT_ECHO_S, Restarts, SWITCH_GAP_S, due, from_left_account, wait_seconds};

const NOW: f64 = 1_797_600_000.0;

fn ev(line: &str) -> Event {
    parse_event(line, NOW).expect(line)
}

#[test]
fn the_stream_lines_the_supervisor_needs_are_recognised() {
    let cases: &[(&str, Event)] = &[
        (r#"{"type":"system","subtype":"init","session_id":"s1"}"#, Event::Init { session_id: "s1".into() }),
        (r#"{"type":"assistant","message":{}}"#, Event::Assistant { doing: None, tools: 0 }),
        (
            r#"{"type":"result","subtype":"success","is_error":false,"result":"fertig"}"#,
            Event::Result { is_error: false, subtype: "success".into(), text: "fertig".into() },
        ),
        (r#"{"type":"system","subtype":"background_tasks_changed","tasks":[{"task_id":"a"},{"task_id":"b"}]}"#, Event::Background { running: 2 }),
        (r#"{"type":"system","subtype":"background_tasks_changed","tasks":[]}"#, Event::Background { running: 0 }),
        (r#"{"type":"system","subtype":"task_notification","task_id":"a","status":"completed"}"#, Event::TaskDone),
        (
            r#"{"type":"system","subtype":"task_notification","owned_by_subagent":true}"#,
            Event::Other("system/task_notification".into()),
        ),
        (r#"{"type":"system","subtype":"hook_started"}"#, Event::Other("system/hook_started".into())),
        (r#"{"type":"user"}"#, Event::Other("user".into())),
    ];
    for (line, want) in cases {
        assert_eq!(&ev(line), want, "{line}");
    }
    assert_eq!(parse_event("kein json", NOW), None);
    assert_eq!(parse_event(r#"{"subtype":"init"}"#, NOW), None);
}

#[test]
fn a_rate_limit_event_carries_both_windows_in_percent() {
    let line = r#"{"type":"rate_limit_event","rate_limit_info":{"unifiedWindows":{"five_hour":{"utilization":0.56,"resetsAt":1797640800},"seven_day":{"utilization":0.2,"resetsAt":1798000000}}}}"#;
    let Event::RateLimit(live) = ev(line) else { panic!("kein RateLimit") };
    assert_eq!(live.session.map(|w| (w.percent, w.resets_at)), Some((56, Some(1_797_640_800.0))));
    assert_eq!(live.week.map(|w| w.percent), Some(20));
    assert_eq!(ev(r#"{"type":"rate_limit_event","rate_limit_info":{}}"#), Event::Other("rate_limit_event".into()));
}

fn run(events: &[Event]) -> Progress {
    let mut p = Progress::default();
    p.sent();
    for e in events {
        p.apply(e);
    }
    p
}

fn result(is_error: bool, subtype: &str) -> Event {
    Event::Result { is_error, subtype: subtype.into(), text: "t".into() }
}

#[test]
fn stdin_closes_only_after_a_result_with_no_open_turn_and_no_background_task() {
    let init = Event::Init { session_id: "s".into() };
    let cases: Vec<(&str, Vec<Event>, bool)> = vec![
        ("noch keine Antwort", vec![init.clone(), Event::Assistant { doing: None, tools: 0 }], false),
        ("Ergebnis, nichts im Hintergrund", vec![init.clone(), result(false, "success")], true),
        ("Ergebnis, aber ein Unteragent läuft", vec![Event::Background { running: 1 }, result(false, "success")], false),
        (
            "Unteragent fertig, die Runde danach läuft noch",
            vec![Event::Background { running: 1 }, result(false, "success"), Event::TaskDone, Event::Background { running: 0 }],
            false,
        ),
        (
            "Runde nach dem Unteragenten endet",
            vec![Event::Background { running: 1 }, result(false, "success"), Event::TaskDone, Event::Background { running: 0 }, result(false, "success")],
            true,
        ),
        ("Aufgabe meldet sich mitten in der Runde: vielleicht folgt noch eine", vec![init.clone(), Event::TaskDone, result(false, "success")], false),
        ("die folgende Runde läuft", vec![init.clone(), result(false, "success"), init.clone()], false),
        ("Fehlerergebnis beendet die Runde auch", vec![result(true, "success")], true),
    ];
    for (what, events, want) in cases {
        assert_eq!(run(&events).finished(), want, "{what}");
    }
    assert_eq!(run(std::slice::from_ref(&init)).session_id.as_deref(), Some("s"));
    let mut p = run(&[init, Event::TaskDone, result(false, "success")]);
    assert!(!p.at_rest(), "ein Umzug verlöre die Nachricht");
    p.none_followed();
    assert!(p.finished() && p.at_rest());
}

#[test]
fn an_ending_is_done_only_after_a_clean_result_and_a_crash_or_api_error_is_retried() {
    let cases: Vec<(&str, Vec<Event>, Ending)> = vec![
        ("sauber fertig", vec![result(false, "success")], Ending::Done),
        ("Absturz ohne Ergebnis", vec![Event::Assistant { doing: None, tools: 0 }], Ending::Retry),
        ("Absturz mit laufendem Unteragenten", vec![Event::Background { running: 1 }, result(false, "success")], Ending::Retry),
        ("Limit oder API-Fehler", vec![result(true, "success")], Ending::Retry),
        ("Rundengrenze erreicht", vec![result(true, "error_max_turns")], Ending::Failed),
        ("Budget erreicht", vec![result(true, "error_max_budget_usd")], Ending::Failed),
    ];
    for (what, events, want) in cases {
        assert_eq!(run(&events).ending(), want, "{what}");
    }
}

#[test]
fn a_restart_keeps_the_session_but_starts_a_fresh_turn() {
    let mut p = run(&[Event::Init { session_id: "s".into() }, Event::Background { running: 2 }, result(false, "success")]);
    p.restarted();
    assert_eq!((p.session_id.as_deref(), p.background, p.last.is_none(), p.turn_open), (Some("s"), 0, true, false));
}

fn switch_to<'a>(current: &str, choices: &[Choice<'a>], last: Option<f64>, now: f64) -> Option<&'a str> {
    deck_core::worker::admission::switch_to(current, choices, last, now, &HashMap::new(), &Limits::default(), |_| true)
}

fn standing(session: Option<i64>, week: Option<i64>, week_end_h: Option<i64>) -> Standing {
    Standing { session, week, week_resets_at: week_end_h.map(|h| NOW as i64 + h * 3600) }
}

#[test]
fn a_worker_is_due_from_ninety_percent_in_either_window() {
    let cases = [
        (standing(Some(89), Some(89), None), false),
        (standing(Some(90), None, None), true),
        (standing(None, Some(95), None), true),
        (standing(None, None, None), false),
    ];
    for (s, want) in cases {
        assert_eq!(due(&s), want, "{s:?}");
    }
}

#[test]
fn a_worker_switches_to_the_best_account_with_room_at_most_once_in_ten_minutes() {
    let choices = |main: Standing| {
        vec![
            Choice { id: "main", signed_in: true, standing: main },
            Choice { id: "a2", signed_in: true, standing: standing(Some(10), Some(10), Some(100)) },
            Choice { id: "uke", signed_in: true, standing: standing(Some(10), Some(10), Some(20)) },
            Choice { id: "aus", signed_in: false, standing: standing(Some(0), Some(0), Some(1)) },
        ]
    };
    let full = standing(Some(92), Some(40), Some(50));
    type Case<'a> = (&'a str, Vec<Choice<'a>>, Option<f64>, Option<&'a str>);
    let cases: Vec<Case> = vec![
        ("fällig, Woche von uke endet zuerst", choices(full), None, Some("uke")),
        ("nicht fällig", choices(standing(Some(70), Some(40), Some(50))), None, None),
        ("eben erst gewechselt", choices(full), Some(NOW - SWITCH_GAP_S + 5.0), None),
        ("Sperre vorbei", choices(full), Some(NOW - SWITCH_GAP_S), Some("uke")),
        (
            "kein Ziel mit Luft",
            vec![Choice { id: "main", signed_in: true, standing: full }, Choice { id: "a2", signed_in: true, standing: standing(Some(85), None, None) }],
            None,
            None,
        ),
    ];
    for (what, c, last, want) in cases {
        assert_eq!(switch_to("main", &c, last, NOW), want, "{what}");
    }
    assert_eq!(switch_to("weg", &choices(full), None, NOW), None, "unbekanntes eigenes Konto: bleiben");
}

#[test]
fn three_restarts_in_ten_minutes_are_allowed_and_old_ones_fall_out() {
    let mut r = Restarts::default();
    for t in [0.0, 100.0, 200.0] {
        assert!(r.allow(NOW + t));
        r.note(NOW + t);
    }
    assert!(!r.allow(NOW + 300.0), "der vierte in zehn Minuten");
    assert!(r.allow(NOW + 600.0), "der erste fällt nach zehn Minuten heraus");
}

#[test]
fn waiting_lasts_until_the_earliest_future_reset_within_bounds() {
    let cases: &[(&[f64], f64)] = &[
        (&[], 1800.0),
        (&[NOW - 10.0], 1800.0),
        (&[NOW + 600.0, NOW + 300.0], 330.0),
        (&[NOW + 5.0], 60.0),
        (&[NOW + 7200.0], 1800.0),
    ];
    for (resets, want) in cases {
        assert_eq!(wait_seconds(resets, NOW), *want, "{resets:?}");
    }
}

fn argv(words: &str) -> Vec<String> {
    words.split(' ').map(String::from).collect()
}

#[test]
fn the_command_line_is_read_strictly() {
    let Command::Start { spec, prompt } =
        parse(&argv("start w1 --cwd C:/x --prompt hallo --model haiku --account a2 -- --strict-mcp-config --allowedTools Agent")).unwrap()
    else {
        panic!()
    };
    assert_eq!((spec.name.as_str(), spec.cwd.as_str(), spec.model.as_deref(), spec.account.as_deref()), ("w1", "C:/x", Some("haiku"), Some("a2")));
    assert_eq!(spec.extra, argv("--strict-mcp-config --allowedTools Agent"));
    assert_eq!(prompt, PromptSource::Text("hallo".into()));
    assert_eq!(parse(&argv("wait w1 --timeout 30")).unwrap(), Command::Wait { name: "w1".into(), timeout: Some(30.0) });
    assert_eq!(parse(&argv("list --json")).unwrap(), Command::List { json: true });
    assert_eq!(parse(&argv("switch w1")).unwrap(), Command::Switch { name: "w1".into(), to: None });
    assert_eq!(parse(&argv("resume w1")).unwrap(), Command::Resume { name: Some("w1".into()) });
    assert_eq!(parse(&argv("resume --lost")).unwrap(), Command::Resume { name: None });
    let Command::Start { spec, .. } = parse(&argv("start w2 --cwd C:/x --prompt x --after w1,w0 --priority 3")).unwrap() else { panic!() };
    assert_eq!((spec.after, spec.priority), (argv("w1 w0"), 3));
    assert_eq!(parse(&argv("limit")).unwrap(), Command::Limit(LimitChange::default()));
    let week = Some(("uke".to_string(), WeekLimit { percent: 0, until: Some(1_798_066_800.0) }));
    let change = LimitChange { week, max_workers: Some(6), per_account: None };
    assert_eq!(parse(&argv("limit --account uke --week 0 --until 2026-12-24T00:00+01:00 --max 6")).unwrap(), Command::Limit(change));
    assert_eq!(parse(&argv("send w1 --prompt-file p.md")).unwrap(), Command::Send { name: "w1".into(), prompt: PromptSource::File("p.md".into()) });
    for bad in [
        "start w1 --prompt x",
        "start w1 --cwd C:/x",
        "start w1 --cwd C:/x --prompt x --prompt-file y",
        "start W1 --cwd C:/x --prompt x",
        "wait w1 --model x",
        "stop w1 -- x",
        "wait",
        "tanz w1",
        "start w1 --cwd C:/x --prompt x --after W0",
        "resume",
        "resume w1 --lost",
        "limit --account uke",
        "limit --account uke --week 101",
        "limit --account uke --week 0 --until 2026-12-24T00:00",
        "limit --until 2026-12-24T00:00Z",
        "limit --max 0",
    ] {
        assert!(parse(&argv(bad)).is_err(), "{bad}");
    }
    assert!(valid_name("rust-schwarm_7") && !valid_name("") && !valid_name("a/b") && !valid_name(&"x".repeat(41)));
}

#[test]
fn claude_gets_the_fixed_stream_flags_then_options_then_resume_and_the_extra_arguments_last() {
    let spec = Spec { model: Some("haiku".into()), effort: Some("low".into()), extra: argv("--allowedTools Agent"), ..Spec::default() };
    assert_eq!(
        claude_args(&spec, Some("s1")),
        argv(
            "-p --input-format stream-json --output-format stream-json --verbose --allow-account-switch --model haiku --effort low --resume s1 --allowedTools Agent"
        )
    );
    assert_eq!(claude_args(&Spec::default(), None).len(), 7);
    assert_eq!(user_line("a\"b"), r#"{"type":"user","message":{"role":"user","content":"a\"b"}}"#);
}

#[test]
fn the_state_file_survives_a_round_trip_and_foreign_json_is_none() {
    let rec = WorkerRecord {
        name: "w1".into(),
        phase: Phase::Waiting,
        supervisor: Some(Proc { pid: 7, started: 99 }),
        account: "a2".into(),
        wait_until: Some(NOW),
        ..WorkerRecord::default()
    };
    let json = rec.to_json();
    assert_eq!(json["phase"], "waiting");
    assert_eq!(WorkerRecord::parse(&json), Some(rec));
    assert_eq!(WorkerRecord::parse(&serde_json::json!({"phase": "done"})), None);
    assert_eq!(WorkerRecord::parse(&serde_json::json!([1])), None);
    assert_eq!([Phase::Done, Phase::Failed, Phase::Stopped, Phase::Running].map(Phase::exit_code), [0, 1, 2, 1]);
    assert!(Phase::Stopped.is_final() && !Phase::Waiting.is_final());
}

#[test]
fn the_owner_is_the_chat_and_its_window_and_empty_outside_a_chat() {
    let env = |k: &str| match k {
        "CLAUDE_CODE_SESSION_ID" => Some("s1".to_string()),
        "AGENT_DECK_SHELL" => Some("7.99".to_string()),
        _ => None,
    };
    assert_eq!(Owner::from_env(env), Owner { session: Some("s1".into()), shell: Some("7.99".into()) });
    assert_eq!(Owner::from_env(|_| Some(String::new())), Owner::default());
}

#[test]
fn an_answer_that_still_ran_under_the_left_account_is_recognised_by_its_resets() {
    let live = |pct: i64, five: f64, week: Option<f64>| Live {
        ts: NOW,
        session: Some(Window { percent: pct, resets_at: Some(five) }),
        week: week.map(|at| Window { percent: 50, resets_at: Some(at) }),
    };
    let left = live(93, 1000.0, Some(9000.0));
    assert!(from_left_account(&live(95, 1000.0, Some(9000.0)), &left, NOW, NOW + 5.0));
    assert!(from_left_account(&live(95, 1000.0, None), &left, NOW, NOW + 5.0), "ein Fenster reicht, wenn das andere fehlt");
    assert!(!from_left_account(&live(3, 2000.0, Some(9000.0)), &left, NOW, NOW + 5.0), "anderes 5-Stunden-Fenster: neues Konto");
    assert!(!from_left_account(&live(95, 1000.0, Some(9000.0)), &left, NOW, NOW + LEFT_ECHO_S), "später läuft dort keine Anfrage mehr");
    let unknown = Live { ts: NOW, session: Some(Window { percent: 1, resets_at: None }), week: None };
    assert!(!from_left_account(&unknown, &left, NOW, NOW + 5.0));
}
