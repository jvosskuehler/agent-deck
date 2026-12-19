//! Wann eine Antwort mit einem API-Fehler endet (`api_stop.rs`). Die Einträge haben die
//! Form, die Claude Code beim Erreichen eines Limits schreibt (gekürzt).

use std::collections::HashMap;
use std::io::Write;
use std::path::Path;

use deck_core::api_stop::{ApiStop, ApiStopWatch, STOP_ERROR, TAIL_BYTES, ended_at_limit, last_stop, main_turn_over, model_limit_hit, read_tail, turn_ended};
use deck_core::isotime::parse_iso;
use deck_core::slot_state::SlotState;
use serde_json::{Value, json};

fn at(t: &str) -> String {
    format!("2026-11-27T{t}Z")
}

fn secs(t: &str) -> f64 {
    parse_iso(&at(t)).unwrap()
}

fn prompt(t: &str) -> String {
    json!({"type": "user", "isSidechain": false, "timestamp": at(t), "message": {"role": "user", "content": "Mach weiter."}}).to_string()
}

fn answer(t: &str) -> String {
    json!({"type": "assistant", "isSidechain": false, "timestamp": at(t), "message": {"role": "assistant", "content": [{"type": "text", "text": "Fertig."}]}}).to_string()
}

fn api_error(t: &str, error: &str, sidechain: bool) -> String {
    json!({"type": "assistant", "isSidechain": sidechain, "timestamp": at(t), "isApiErrorMessage": true, "error": error,
        "apiErrorStatus": 429, "apiErrorType": "rate_limit_error",
        "message": {"role": "assistant", "stop_reason": "stop_sequence", "content": [{"type": "text", "text": "You've hit your 5-hour limit · resets 5:20pm"}]}})
    .to_string()
}

/// Was Claude nach dem Fehler noch schreibt: kein Gespräch.
fn trailer() -> Vec<String> {
    vec![
        json!({"type": "system", "subtype": "informational", "isSidechain": false, "timestamp": at("14:10:36.375")}).to_string(),
        json!({"type": "file-history-snapshot"}).to_string(),
        json!({"type": "cost-state"}).to_string(),
        json!({"type": "last-prompt"}).to_string(),
    ]
}

fn text_of(lines: &[String]) -> String {
    lines.iter().map(|l| format!("{l}\n")).collect()
}

fn stopped_chat() -> Vec<String> {
    let mut lines = vec![prompt("14:10:35.824"), api_error("14:10:36.370", "rate_limit", false)];
    lines.extend(trailer());
    lines
}

#[test]
fn a_transcript_whose_last_conversational_entry_is_an_api_error_has_stopped() {
    let stop = last_stop(&text_of(&stopped_chat())).unwrap();
    assert_eq!(stop, ApiStop { at: secs("14:10:36.370"), error: "rate_limit".into() });
    // Auch andere Fehler der API beenden die Antwort; fehlt die Art, heißt sie `unknown`.
    assert_eq!(last_stop(&text_of(&[prompt("14:00:00"), api_error("14:00:01", "server_error", false)])).unwrap().error, "server_error");
    let bare = json!({"type": "assistant", "timestamp": at("14:00:01"), "isApiErrorMessage": true}).to_string();
    assert_eq!(last_stop(&text_of(&[bare])).unwrap().error, "unknown");
}

#[test]
fn a_normal_answer_a_new_prompt_or_an_empty_transcript_is_no_stop() {
    assert_eq!(last_stop(""), None);
    assert_eq!(last_stop(&text_of(&[prompt("14:00:00"), answer("14:00:05")])), None);
    let mut again = stopped_chat();
    again.push(prompt("14:12:00"));
    assert_eq!(last_stop(&text_of(&again)), None, "nach dem Fehler eine neue Frage: er arbeitet wieder");
    // Ein Fehler ohne lesbare Zeit taugt nicht als Beleg.
    let timeless = json!({"type": "assistant", "isApiErrorMessage": true, "error": "rate_limit"}).to_string();
    assert_eq!(last_stop(&text_of(&[timeless])), None);
}

#[test]
fn subagents_local_commands_and_broken_lines_after_the_error_do_not_count() {
    let mut lines = stopped_chat();
    lines.push(json!({"type": "user", "isSidechain": true, "timestamp": at("14:10:40"), "message": {"content": "Unteragent"}}).to_string());
    lines.push(json!({"type": "user", "isSidechain": false, "isMeta": true, "timestamp": at("14:10:50"), "message": {"content": "Caveat"}}).to_string());
    lines.push(json!({"type": "user", "isSidechain": false, "timestamp": at("14:10:51"), "message": {"content": "<command-name>/usage</command-name>"}}).to_string());
    lines.push("{\"type\": \"user\", \"isSidechain\": false, \"mess".into());
    assert_eq!(last_stop(&text_of(&lines)).unwrap().at, secs("14:10:36.370"));
    // Ein Fehler nur im Unteragenten beendet die Antwort des Hauptverlaufs nicht.
    assert_eq!(last_stop(&text_of(&[prompt("14:00:00"), answer("14:00:05"), api_error("14:00:06", "rate_limit", true)])), None);
}

#[test]
fn the_turn_is_over_only_for_a_working_status_with_no_report_after_the_error() {
    let stop = ApiStop { at: 1000.0, error: "rate_limit".into() };
    assert!(turn_ended("thinking", 999.5, &stop) && turn_ended("running", 1000.0, &stop));
    assert!(!turn_ended("thinking", 1000.1, &stop), "eine Meldung nach dem Fehler: neue Frage");
    for status in ["waiting", "idle", "done", "none", ""] {
        assert!(!turn_ended(status, 999.0, &stop), "{status}");
    }
}

#[test]
fn only_the_tail_of_a_large_transcript_is_read_and_its_cut_first_line_is_dropped() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.jsonl");
    let mut f = std::fs::File::create(&path).unwrap();
    let filler = json!({"type": "api-request-blob", "blob": "x".repeat(1000)}).to_string();
    for _ in 0..(2 * TAIL_BYTES as usize / filler.len()) {
        writeln!(f, "{filler}").unwrap();
    }
    f.write_all(text_of(&stopped_chat()).as_bytes()).unwrap();
    drop(f);
    let tail = read_tail(&path, TAIL_BYTES).unwrap();
    assert!(tail.len() as u64 <= TAIL_BYTES);
    assert!(tail.starts_with(&filler), "die angeschnittene erste Zeile fällt weg");
    assert_eq!(last_stop(&tail).unwrap().error, "rate_limit");
    assert_eq!(read_tail(&dir.path().join("fehlt.jsonl"), TAIL_BYTES), None);
}

fn state(status: &str, ts: f64, transcript: &Path) -> SlotState {
    json!({"slot": "B4", "status": status, "ts": ts, "transcript": transcript.to_string_lossy()}).as_object().unwrap().clone()
}

fn settle(w: &mut ApiStopWatch, st: SlotState) -> (Vec<(String, String)>, Value) {
    let mut states: HashMap<String, SlotState> = [("B4".to_string(), st)].into();
    let fresh = w.settle(&mut states);
    (fresh, Value::Object(states.remove("B4").unwrap()))
}

#[test]
fn a_slot_that_reports_work_but_stopped_at_the_api_counts_as_done_and_is_told_once() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.jsonl");
    std::fs::write(&path, text_of(&[prompt("14:10:35.824")])).unwrap();
    let asked = secs("14:10:35.900");
    let mut w = ApiStopWatch::default();
    let (fresh, st) = settle(&mut w, state("thinking", asked, &path));
    assert!(fresh.is_empty() && st["status"] == "thinking", "noch kein Fehler: er arbeitet");

    std::fs::write(&path, text_of(&stopped_chat())).unwrap();
    let (fresh, st) = settle(&mut w, state("thinking", asked, &path));
    assert_eq!(fresh, [("B4".to_string(), "rate_limit".to_string())]);
    assert_eq!((st["status"].as_str(), st[STOP_ERROR].as_str()), (Some("done"), Some("rate_limit")));
    let (fresh, st) = settle(&mut w, state("thinking", asked, &path));
    assert!(fresh.is_empty() && st["status"] == "done", "jeden Takt fertig, aber nur einmal gemeldet");

    // Eine neue Frage: der Hook meldet nach dem Fehler, das Transcript zieht gleich nach.
    let (fresh, st) = settle(&mut w, state("thinking", secs("14:12:00.100"), &path));
    assert!(fresh.is_empty() && st["status"] == "thinking" && st.get(STOP_ERROR).is_none());
    // Scheitert auch sie, wird das wieder einmal gemeldet.
    let mut again = stopped_chat();
    again.extend([prompt("14:12:00"), api_error("14:12:00.600", "rate_limit", false)]);
    std::fs::write(&path, text_of(&again)).unwrap();
    assert_eq!(settle(&mut w, state("thinking", secs("14:12:00.100"), &path)).0.len(), 1);
}

#[test]
fn a_question_a_missing_transcript_and_a_broken_last_line_leave_the_status_alone() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.jsonl");
    std::fs::write(&path, text_of(&stopped_chat())).unwrap();
    let asked = secs("14:10:35.900");
    let mut w = ApiStopWatch::default();
    assert_eq!(settle(&mut w, state("waiting", asked, &path)).1["status"], "waiting", "eine Rückfrage verschwindet nie");
    assert_eq!(settle(&mut w, state("thinking", asked, &dir.path().join("fehlt.jsonl"))).1["status"], "thinking");
    let mut no_path = state("thinking", asked, &path);
    no_path.remove("transcript");
    assert_eq!(settle(&mut w, no_path).1["status"], "thinking");
    // Die letzte Zeile ist erst halb geschrieben: der Fehler davor gilt.
    std::fs::write(&path, text_of(&stopped_chat()) + "{\"type\": \"cost-st").unwrap();
    assert_eq!(settle(&mut w, state("running", asked, &path)).1["status"], "done");
    // Eine halb geschriebene Fehlerzeile gilt noch nicht.
    let half = api_error("14:10:36.370", "rate_limit", false);
    std::fs::write(&path, text_of(&[prompt("14:10:35.824")]) + &half[..half.len() / 2]).unwrap();
    assert_eq!(settle(&mut w, state("thinking", asked, &path)).1["status"], "thinking");
}

/// Claude schloss die Antwort im Kulanzrest selbst ab und kündigte an, später weiterzumachen.
fn limit_notice(t: &str) -> String {
    json!({"type": "system", "subtype": "informational", "isSidechain": false, "timestamp": at(t), "level": "notice",
        "content": "Usage limit reached · set to continue automatically at 3:10am"})
    .to_string()
}

#[test]
fn a_conversation_ends_at_the_limit_with_a_rate_limit_error_or_the_notice_to_continue_later() {
    let mut error = vec![prompt("14:10:00"), api_error("14:10:30", "rate_limit", false)];
    error.extend(trailer());
    assert!(ended_at_limit(&error.join("\n")));
    let mut notice = vec![prompt("14:10:00"), answer("14:10:30"), limit_notice("14:10:31")];
    notice.extend(trailer());
    assert!(ended_at_limit(&notice.join("\n")));
}

#[test]
fn other_errors_a_normal_answer_or_a_newer_question_are_not_the_limit() {
    assert!(!ended_at_limit(&[prompt("14:10:00"), api_error("14:10:30", "server_error", false)].join("\n")));
    assert!(!ended_at_limit(&[prompt("14:10:00"), answer("14:10:30")].join("\n")));
    assert!(!ended_at_limit(&[limit_notice("14:10:00"), prompt("14:12:00"), answer("14:12:30")].join("\n")));
    assert!(!ended_at_limit(&[prompt("14:10:00"), answer("14:10:30"), api_error("14:10:40", "rate_limit", true)].join("\n")), "ein Unteragent");
}

/// Meldung eines Unteragenten, der selbst am Limit scheiterte.
fn task_notification(t: &str) -> String {
    json!({"type": "user", "isSidechain": false, "timestamp": at(t), "origin": {"kind": "task-notification", "producer": "session-task"},
        "message": {"role": "user", "content": "<task-notification>\n<status>failed</status>\n</task-notification>"}})
    .to_string()
}

#[test]
fn a_task_notification_after_the_limit_keeps_the_conversation_at_the_limit() {
    let mut chat = vec![task_notification("14:10:00"), api_error("14:10:01", "rate_limit", false)];
    chat.extend(trailer());
    chat.push(task_notification("14:10:06"));
    assert!(ended_at_limit(&chat.join("\n")));
    assert!(!main_turn_over(&chat.join("\n")), "die Meldung selbst ist noch offen");
    chat.push(answer("14:10:20"));
    assert!(!ended_at_limit(&chat.join("\n")), "beantwortet: das Limit ist vorbei");
    assert!(!ended_at_limit(&[answer("14:10:00"), task_notification("14:10:06")].join("\n")), "ohne Limit davor");
}

fn reply(t: &str, stop_reason: serde_json::Value, sidechain: bool) -> String {
    json!({"type": "assistant", "isSidechain": sidechain, "timestamp": at(t),
        "message": {"role": "assistant", "stop_reason": stop_reason, "content": [{"type": "text", "text": "Stand"}]}})
    .to_string()
}

#[test]
fn the_main_turn_is_over_after_its_last_reply_even_while_a_subagent_works_on() {
    let mut chat = vec![prompt("14:10:00"), reply("14:10:30", json!("end_turn"), false)];
    chat.extend(trailer());
    chat.push(json!({"type": "queue-operation", "operation": "remove", "timestamp": at("14:12:00")}).to_string());
    assert!(main_turn_over(&chat.join("\n")));
    chat.push(reply("14:13:00", json!("tool_use"), true));
    assert!(main_turn_over(&chat.join("\n")), "der Unteragent zählt nicht");
    assert!(main_turn_over(&stopped_chat().join("\n")), "ein API-Fehler beendet sie auch");
}

#[test]
fn the_main_turn_goes_on_while_a_tool_runs_a_question_is_open_or_the_end_is_unknown() {
    assert!(!main_turn_over(&[prompt("14:10:00"), reply("14:10:30", json!("tool_use"), false)].join("\n")));
    assert!(!main_turn_over(&[reply("14:10:30", json!("end_turn"), false), prompt("14:11:00")].join("\n")));
    assert!(!main_turn_over(&[prompt("14:10:00"), reply("14:10:30", json!(null), false)].join("\n")));
    assert!(!main_turn_over(""));
}

fn limit_error(msg: &str) -> String {
    json!({"type": "assistant", "isSidechain": false, "timestamp": at("14:10:10"), "isApiErrorMessage": true, "error": "rate_limit",
        "message": {"role": "assistant", "content": [{"type": "text", "text": msg}]}})
    .to_string()
}

#[test]
fn a_reply_ending_at_a_model_limit_names_that_model() {
    let chat = [prompt("14:10:00"), limit_error("You've hit your Fable limit · resets 3am")];
    assert_eq!(model_limit_hit(&chat.join("\n")).as_deref(), Some("Fable"));
}

#[test]
fn the_five_hour_or_weekly_limit_or_a_later_prompt_is_no_model_limit() {
    for msg in ["You've hit your 5-hour limit · resets 3am", "You've hit your weekly limit · resets Mon"] {
        assert_eq!(model_limit_hit(&[prompt("14:10:00"), limit_error(msg)].join("\n")), None, "{msg}");
    }
    let answered = [limit_error("You've hit your Fable limit"), prompt("14:11:00")];
    assert_eq!(model_limit_hit(&answered.join("\n")), None);
}
