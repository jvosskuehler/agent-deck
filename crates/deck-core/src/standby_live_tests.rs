//! Erfundene Transcript-Zeilen in der Form, die Claude Code schreibt.

use serde_json::{Value, json};

use super::*;

const OUT: &str = "C:\\Temp\\claude\\demo\\tasks\\b1.output";

/// Zeitstempel `minute` Minuten nach 10 Uhr.
fn at(minute: u32) -> String {
    format!("2026-03-02T10:{minute:02}:00.000Z")
}

fn secs(minute: u32) -> f64 {
    parse_iso(&at(minute)).expect("Zeitstempel")
}

fn tool_use(minute: u32, id: &str, name: &str, input: Value) -> String {
    json!({"type": "assistant", "timestamp": at(minute), "message": {"role": "assistant", "content": [{"type": "tool_use", "id": id, "name": name, "input": input}]}})
        .to_string()
}

fn tool_result(minute: u32, id: &str, content: &str, result: Value) -> String {
    json!({"type": "user", "timestamp": at(minute), "toolUseResult": result, "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": id, "content": content}]}})
        .to_string()
}

fn shell_start(minute: u32, use_id: &str, task: &str, description: &str) -> [String; 2] {
    [
        tool_use(minute, use_id, "Bash", json!({"command": "make all", "description": description, "run_in_background": true})),
        tool_result(
            minute,
            use_id,
            &format!("Command running in background with ID: {task}. Output is being written to: C:\\Temp\\claude\\demo\\tasks\\{task}.output. You will be notified when it finishes."),
            json!({"stdout": "", "stderr": "", "interrupted": false, "backgroundTaskId": task}),
        ),
    ]
}

fn note(task: &str, status: &str) -> String {
    format!("<task-notification>\n<task-id>{task}</task-id>\n<tool-use-id>toolu_x</tool-use-id>\n<output-file>C:\\Temp\\x.output</output-file>\n<status>{status}</status>\n<summary>Beispiel</summary>\n</task-notification>")
}

/// Die Meldung, wie sie zuerst im Transcript steht.
fn queued(minute: u32, task: &str, status: &str) -> String {
    json!({"type": "queue-operation", "operation": "enqueue", "timestamp": at(minute), "sessionId": "s", "content": note(task, status)}).to_string()
}

fn agent_use(minute: u32, use_id: &str, description: &str) -> String {
    tool_use(minute, use_id, "Agent", json!({"description": description, "prompt": "Beispiel", "subagent_type": "general-purpose"}))
}

fn agent_async(minute: u32, use_id: &str, agent: &str) -> String {
    tool_result(minute, use_id, "Async agent launched successfully.", json!({"isAsync": true, "status": "async_launched", "agentId": agent, "description": "Aus dem Ergebnis", "outputFile": "C:\\Temp\\a.output"}))
}

fn agent_sync_done(minute: u32, use_id: &str) -> String {
    tool_result(minute, use_id, "Bericht", json!({"status": "completed", "agentId": "a-sync", "totalDurationMs": 1000}))
}

fn prompt(minute: u32, text: &str) -> String {
    json!({"type": "user", "timestamp": at(minute), "origin": {"kind": "human"}, "message": {"role": "user", "content": text}}).to_string()
}

fn live(lines: &[String]) -> Live {
    scan(lines.iter().map(String::as_str))
}

fn shell(label: &str, started: f64, output: Option<&str>) -> Running {
    Running { kind: RunKind::Shell, id: label.into(), label: label.into(), started, output: output.map(str::to_string) }
}

fn agent(id: &str) -> Running {
    Running { kind: RunKind::Agent, id: id.into(), label: id.into(), started: 0.0, output: None }
}

fn no_file(_: &str) -> Option<f64> {
    None
}

#[test]
fn a_background_command_without_an_end_is_running_with_its_description_and_output_file() {
    let l = live(&shell_start(5, "toolu_1", "b1", "Tests  laufen\nlassen"));
    assert_eq!(l.shells, vec![Running { kind: RunKind::Shell, id: "b1".into(), label: "Tests laufen lassen".into(), started: secs(5), output: Some(OUT.into()) }]);
    assert!(l.agents.is_empty());
}

#[test]
fn a_command_that_ran_into_its_time_limit_counts_without_the_background_flag() {
    let lines = [
        tool_use(1, "toolu_1", "PowerShell", json!({"command": "build", "description": "Bauen"})),
        tool_result(3, "toolu_1", "Command did not complete within its 120s timeout and was moved to the background (ID: b7). Output is being written to: C:\\Users\\Erika Muster\\tasks\\b7.output", json!({"backgroundTaskId": "b7", "stdout": ""})),
    ];
    let l = live(&lines);
    assert_eq!(l.shells[0].started, secs(1), "gestartet mit dem Aufruf, nicht erst mit dem Zeitlimit");
    assert_eq!(l.shells[0].output.as_deref(), Some("C:\\Users\\Erika Muster\\tasks\\b7.output"));
}

#[test]
fn a_notification_with_a_status_ends_the_command() {
    for status in ["completed", "failed", "killed"] {
        let mut lines = shell_start(5, "toolu_1", "b1", "Tests").to_vec();
        lines.push(queued(9, "b1", status));
        assert_eq!(live(&lines), Live::default(), "{status}");
    }
}

#[test]
fn the_notification_also_counts_as_user_entry_and_as_attachment() {
    let as_user = json!({"type": "user", "timestamp": at(9), "origin": {"kind": "task-notification"}, "message": {"role": "user", "content": note("b1", "completed")}}).to_string();
    let as_attachment = json!({"type": "attachment", "timestamp": at(9), "attachment": {"type": "queued_command", "prompt": note("b1", "failed")}}).to_string();
    for end in [as_user, as_attachment] {
        let mut lines = shell_start(5, "toolu_1", "b1", "Tests").to_vec();
        lines.push(end);
        assert!(live(&lines).shells.is_empty());
    }
}

#[test]
fn a_notification_without_status_is_only_an_interim_report() {
    let mut lines = shell_start(5, "toolu_1", "b1", "Tests").to_vec();
    let event = "<task-notification>\n<task-id>b1</task-id>\n<summary>Beispiel</summary>\n<event>Zeile</event>\n</task-notification>";
    lines.push(json!({"type": "queue-operation", "operation": "enqueue", "timestamp": at(6), "content": event}).to_string());
    assert_eq!(live(&lines).shells.len(), 1);
}

#[test]
fn a_prompt_that_merely_quotes_a_notification_ends_nothing() {
    let mut lines = shell_start(5, "toolu_1", "b1", "Tests").to_vec();
    lines.push(prompt(6, &format!("Was heißt das? {}", note("b1", "completed"))));
    assert_eq!(live(&lines).shells.len(), 1);
}

#[test]
fn stopping_a_task_ends_it_without_a_notification() {
    let mut lines = shell_start(5, "toolu_1", "b1", "Tests").to_vec();
    lines.push(tool_use(7, "toolu_2", "TaskStop", json!({"task_id": "b1"})));
    lines.push(tool_result(7, "toolu_2", "{}", json!({"message": "Successfully stopped task", "task_id": "b1", "task_type": "local_bash", "command": "make all"})));
    assert!(live(&lines).shells.is_empty());
}

#[test]
fn an_end_whose_start_lies_before_the_tail_is_ignored() {
    let mut lines = vec![queued(2, "b0", "completed")];
    lines.extend(shell_start(5, "toolu_1", "b1", "Tests"));
    let l = live(&lines);
    assert_eq!(l.shells.len(), 1);
    assert_eq!(l.shells[0].id, "b1");
}

#[test]
fn a_tail_that_begins_between_call_and_result_still_finds_the_command() {
    let [_, result] = shell_start(5, "toolu_1", "b1", "Tests");
    let l = live(&[result]);
    assert_eq!((l.shells[0].id.as_str(), l.shells[0].label.as_str(), l.shells[0].started), ("b1", "", secs(5)));
}

#[test]
fn broken_lines_and_unknown_shapes_are_skipped() {
    let [call, result] = shell_start(5, "toolu_1", "b1", "Tests");
    let lines = [
        "{\"type\":\"assi".to_string(),
        call,
        "kein JSON".to_string(),
        json!({"type": "user", "message": {"content": 7}}).to_string(),
        json!({"type": "assistant", "message": {"content": [{"type": "tool_use"}, 3]}}).to_string(),
        json!([1, 2]).to_string(),
        result,
    ];
    assert_eq!(live(&lines).shells.len(), 1);
}

#[test]
fn commands_of_a_subagent_do_not_belong_to_this_chat() {
    let lines: Vec<String> = shell_start(5, "toolu_1", "b1", "Tests")
        .iter()
        .map(|l| {
            let mut v: Value = serde_json::from_str(l).unwrap();
            v["isSidechain"] = json!(true);
            v.to_string()
        })
        .collect();
    assert_eq!(live(&lines), Live::default());
}

#[test]
fn a_monitor_counts_as_a_command_until_its_notification() {
    let mut lines = vec![
        tool_use(4, "toolu_m", "Monitor", json!({"command": "tail", "description": "Auf den Lauf achten", "timeout_ms": 60000})),
        tool_result(4, "toolu_m", "Monitor started", json!({"taskId": "m1", "timeoutMs": 60000, "persistent": false})),
    ];
    let l = live(&lines);
    assert_eq!((l.shells[0].id.as_str(), l.shells[0].label.as_str(), l.shells[0].output.clone()), ("m1", "Auf den Lauf achten", None));
    lines.push(queued(8, "m1", "completed"));
    assert!(live(&lines).shells.is_empty());
}

#[test]
fn a_foreground_agent_runs_from_its_call_to_its_result() {
    let mut lines = vec![agent_use(3, "toolu_a", "Quellen lesen")];
    let l = live(&lines);
    assert_eq!(l.agents, vec![Running { kind: RunKind::Agent, id: "toolu_a".into(), label: "Quellen lesen".into(), started: secs(3), output: None }]);
    lines.push(agent_sync_done(6, "toolu_a"));
    assert_eq!(live(&lines), Live::default());
}

#[test]
fn a_background_agent_runs_until_the_notification_with_its_agent_id() {
    let mut lines = vec![agent_use(3, "toolu_a", "Quellen lesen"), agent_async(3, "toolu_a", "a1")];
    let l = live(&lines);
    assert_eq!((l.agents[0].id.as_str(), l.agents[0].label.as_str()), ("a1", "Quellen lesen"));
    lines.push(prompt(4, "weiter"));
    assert_eq!(live(&lines).agents.len(), 1, "eine neue Eingabe beendet ihn nicht");
    lines.push(queued(9, "a1", "completed"));
    assert_eq!(live(&lines), Live::default());
}

#[test]
fn a_background_agent_whose_call_lies_before_the_tail_takes_the_description_from_the_result() {
    let l = live(&[agent_async(3, "toolu_a", "a1")]);
    assert_eq!((l.agents[0].id.as_str(), l.agents[0].label.as_str()), ("a1", "Aus dem Ergebnis"));
}

#[test]
fn a_foreground_agent_without_result_is_over_with_the_next_prompt() {
    let lines = [agent_use(3, "toolu_a", "Quellen lesen"), prompt(5, "anders machen")];
    assert_eq!(live(&lines), Live::default());
}

#[test]
fn a_message_to_a_finished_agent_wakes_it_up_again() {
    let lines = [
        agent_use(3, "toolu_a", "Quellen lesen"),
        agent_async(3, "toolu_a", "a1"),
        queued(5, "a1", "completed"),
        tool_use(6, "toolu_s", "SendMessage", json!({"to": "a1", "message": "noch etwas"})),
        tool_result(6, "toolu_s", "ok", json!({"success": true, "resumedAgentId": "a1", "revivedAgentId": "a1"})),
    ];
    let l = live(&lines);
    assert_eq!((l.agents[0].id.as_str(), l.agents[0].label.as_str(), l.agents_done), ("a1", "Quellen lesen", 0));
}

#[test]
fn done_counts_the_agents_finished_since_the_oldest_running_one_started() {
    let lines = [
        // Ein früherer Schwung, längst fertig: zählt nicht mit.
        agent_use(1, "toolu_0", "alt"),
        agent_sync_done(2, "toolu_0"),
        agent_use(3, "toolu_a", "eins"),
        agent_async(3, "toolu_a", "a1"),
        agent_use(3, "toolu_b", "zwei"),
        agent_async(3, "toolu_b", "a2"),
        agent_use(3, "toolu_c", "drei"),
        agent_async(3, "toolu_c", "a3"),
        queued(7, "a2", "completed"),
    ];
    let l = live(&lines);
    assert_eq!((l.agents.len(), l.agents_done), (2, 1));
    let bar = &bars(&l, secs(8), &no_file, false)[0];
    assert_eq!((bar.label.as_str(), bar.value.as_str(), bar.kind.as_str(), bar.percent), ("Agenten", "1 von 3 fertig", "count", 33));
    assert_eq!(bars(&l, secs(8), &no_file, true)[0].value, "1 of 3 done");
    assert_eq!(bars(&l, secs(8), &no_file, true)[0].label, "Agents");
}

#[test]
fn without_a_running_agent_nothing_is_counted() {
    let lines = [agent_use(1, "toolu_0", "alt"), agent_sync_done(2, "toolu_0")];
    assert_eq!(live(&lines), Live::default());
    assert!(bars(&Live::default(), 0.0, &no_file, false).is_empty());
}

#[test]
fn a_command_tells_when_its_output_last_moved() {
    let l = Live { shells: vec![shell("Tests", 1000.0, Some("x.output"))], ..Live::default() };
    let moved = |seconds: f64| move |_: &str| Some(seconds);
    let value = |now: f64, english: bool| bars(&l, now, &moved(2000.0), english)[0].value.clone();
    assert_eq!(value(2000.0 + 3.0 * 60.0, false), "letzte Ausgabe vor 3 min");
    assert_eq!(value(2000.0 + 3.0 * 60.0, true), "last output 3 min ago");
    assert_eq!(value(2030.0, false), "letzte Ausgabe gerade eben");
    assert_eq!(value(2030.0, true), "last output just now");
    assert_eq!(value(2000.0 + 2.0 * 3600.0, false), "letzte Ausgabe vor 2 Std.");
    assert_eq!(value(2000.0 + 2.0 * 3600.0, true), "last output 2 h ago");
    assert_eq!(value(1990.0, false), "letzte Ausgabe gerade eben", "eine Uhr, die nachgeht, ergibt keine negative Zeit");
    let bar = &bars(&l, 2000.0, &moved(2000.0), false)[0];
    assert_eq!((bar.kind.as_str(), bar.percent), ("wait", 0));
}

#[test]
fn without_a_readable_output_file_the_command_tells_how_long_it_runs() {
    let l = Live { shells: vec![shell("Tests", 1000.0, Some("x.output")), shell("Bauen", 1000.0, None)], ..Live::default() };
    for bar in bars(&l, 1000.0 + 12.0 * 60.0, &no_file, false) {
        assert_eq!(bar.value, "läuft seit 12 min");
    }
    assert_eq!(bars(&l, 1000.0 + 12.0 * 60.0, &no_file, true)[0].value, "running for 12 min");
    assert_eq!(bars(&l, 1020.0, &no_file, false)[0].value, "gerade gestartet");
    assert_eq!(bars(&l, 1020.0, &no_file, true)[0].value, "just started");
    assert_eq!(bars(&l, 1000.0 + 3.0 * 86400.0, &no_file, false)[0].value, "läuft seit 3 Tagen");
}

#[test]
fn a_long_description_is_cut_to_34_characters_with_an_ellipsis() {
    let long = "Überprüfung aller Abhängigkeiten im ganzen Arbeitsbereich";
    let l = Live { shells: vec![shell(long, 0.0, None), shell("", 0.0, None)], ..Live::default() };
    let b = bars(&l, 0.0, &no_file, false);
    assert_eq!(b[0].label, "Überprüfung aller Abhängigkeiten…");
    assert!(b[0].label.chars().count() <= LABEL_CHARS);
    assert_eq!(b[1].label, "Hintergrundbefehl");
    assert_eq!(bars(&l, 0.0, &no_file, true)[1].label, "Background command");
}

#[test]
fn only_a_clear_server_tunnel_or_watcher_is_a_steady_runner() {
    for label in ["Dev server on port 3000", "Server starten", "SSH-Tunnel zur Datenbank", "Serve the docs", "Tests im Watch-Modus", "vite --watch"] {
        assert!(is_steady(label), "{label}");
    }
    for label in ["Watch the build until it is done", "Tests laufen lassen", "Observer pattern tests", "Serverless deploy", ""] {
        assert!(!is_steady(label), "{label}");
    }
    let l = Live { shells: vec![shell("Dev server", 50.0, None), shell("Tests", 10.0, None)], ..Live::default() };
    let de = bars(&l, 100.0, &no_file, false);
    assert_eq!(de[0].label, "Tests", "was endet, steht vor dem Dauerläufer");
    assert_eq!((de[1].value.as_str(), de[1].kind.as_str(), de[1].percent), ("Dauerläufer", "steady", 0));
    assert_eq!(bars(&l, 100.0, &no_file, true)[1].value, "keeps running");
}

#[test]
fn more_than_three_things_end_in_one_line_for_the_rest() {
    let shells = vec![shell("eins", 1.0, None), shell("zwei", 2.0, None), shell("drei", 3.0, None), shell("vier", 4.0, None)];
    let three = Live { shells: shells[..3].to_vec(), ..Live::default() };
    assert_eq!(bars(&three, 10.0, &no_file, false).iter().map(|b| b.label.as_str()).collect::<Vec<_>>(), ["drei", "zwei", "eins"]);
    let l = Live { shells, agents: vec![agent("a1")], agents_done: 0 };
    let de = bars(&l, 10.0, &no_file, false);
    assert_eq!(de.iter().map(|b| b.label.as_str()).collect::<Vec<_>>(), ["Agenten", "vier", "+3 weitere"]);
    assert_eq!((de[2].kind.as_str(), de[2].value.as_str()), ("steady", ""));
    assert_eq!(bars(&l, 10.0, &no_file, true)[2].label, "+3 more");
}

#[test]
fn no_text_of_the_card_contains_a_dash() {
    let l = Live {
        shells: vec![shell("Dev server", 0.0, None), shell("Tests", 0.0, Some("x")), shell("Bauen", 0.0, None), shell("", 0.0, None)],
        agents: vec![agent("a1")],
        agents_done: 2,
    };
    let seen = |_: &str| Some(0.0);
    for english in [false, true] {
        for now in [0.0, 600.0, 7200.0, 400_000.0] {
            for l in [&l, &Live { shells: l.shells[..2].to_vec(), ..Live::default() }] {
                for bar in bars(l, now, &seen, english).into_iter().chain(bars(l, now, &no_file, english)) {
                    assert!(!format!("{}{}", bar.label, bar.value).contains(['—', '–']), "{bar:?}");
                }
            }
        }
    }
}
