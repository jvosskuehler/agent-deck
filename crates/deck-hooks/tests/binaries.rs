//! Die gebauten Programme als echte Prozesse: Exit 0 auf jedem Pfad (Claude Code liest
//! alles andere als Veto) und die Statuszeile als UTF-8. Jeder Lauf bekommt ein
//! Wegwerf-`LOCALAPPDATA`; ohne `AGENT_SLOT` fände er sonst über die Prozesskette den
//! Slot der Session, in der die Tests laufen, und überschriebe deren echte Dateien.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

fn run(exe: &str, args: &[&str], local: &Path, slot: Option<&str>, stdin: &[u8]) -> Output {
    let mut cmd = Command::new(exe);
    cmd.args(args)
        .env("LOCALAPPDATA", local)
        .env_remove("AGENT_SLOT")
        .env_remove("AGENT_DECK_ACCOUNT")
        .env_remove("AGENT_DECK_STATE")
        .env_remove("AGENT_DECK_CLAUDE_DIR")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(s) = slot {
        cmd.env("AGENT_SLOT", s);
    }
    let mut child = cmd.spawn().expect("Programm startet");
    let _ = child.stdin.take().unwrap().write_all(stdin);
    child.wait_with_output().unwrap()
}

const REPORT: &str = env!("CARGO_BIN_EXE_deck-report");
const STATUSLINE: &str = env!("CARGO_BIN_EXE_deck-statusline");

#[test]
fn the_report_program_writes_the_state_file_and_exits_zero() {
    let local = tempfile::tempdir().unwrap();
    let out = run(REPORT, &["thinking"], local.path(), Some("Q7"), r#"{"prompt": "Größe für Ü"}"#.as_bytes());
    assert_eq!(out.status.code(), Some(0));
    let p = local.path().join("claude-agent-deck").join("state").join("Q7.json");
    let rec: serde_json::Value = serde_json::from_slice(&std::fs::read(p).unwrap()).unwrap();
    assert_eq!((rec["status"].as_str(), rec["prompt"].as_str()), (Some("thinking"), Some("Größe für Ü")));
}

#[test]
fn every_path_ends_with_exit_zero_even_when_writing_is_impossible() {
    let local = tempfile::tempdir().unwrap();
    // Ein Ordner kann nicht angelegt werden, wo schon eine Datei liegt.
    let blocked = local.path().join("datei");
    std::fs::write(&blocked, "x").unwrap();
    for (args, stdin) in [(vec!["done"], &b"{kaputt"[..]), (vec![], &b""[..]), (vec!["waiting"], &b"[1]"[..]), (vec!["idle"], &[0xff, 0xfe][..])] {
        assert_eq!(run(REPORT, &args, &blocked, Some("Q1"), stdin).status.code(), Some(0), "{args:?}");
        assert_eq!(run(REPORT, &args, local.path(), None, stdin).status.code(), Some(0), "{args:?}");
        assert_eq!(run(STATUSLINE, &[], &blocked, Some("Q1"), stdin).status.code(), Some(0), "{args:?}");
    }
}

#[test]
fn a_permission_request_gets_no_output_so_claude_code_shows_its_dialog() {
    // Exit 0 ohne Ausgabe ist bei PermissionRequest „keine Entscheidung“: ein JSON mit
    // `decision` erlaubte oder verweigerte an der Stelle des Menschen.
    let local = tempfile::tempdir().unwrap();
    let input = r#"{"hook_event_name": "PermissionRequest", "tool_name": "Write", "tool_input": {"file_path": "/tmp/x"}}"#;
    for slot in [Some("Q2"), None] {
        let out = run(REPORT, &["waiting"], local.path(), slot, input.as_bytes());
        assert_eq!(out.status.code(), Some(0));
        assert!(out.stdout.is_empty() && out.stderr.is_empty(), "{slot:?}: {:?}", String::from_utf8_lossy(&out.stdout));
    }
    let p = local.path().join("claude-agent-deck").join("state").join("Q2.json");
    assert!(std::fs::read_to_string(p).unwrap().contains(r#""status":"waiting""#));
}

#[test]
fn the_status_line_arrives_as_utf8_even_with_umlauts() {
    let local = tempfile::tempdir().unwrap();
    let data = r#"{"model": {"display_name": "Opus"}, "session_name": "Eigenes Terminal für Claude Code"}"#.as_bytes();
    let out = run(STATUSLINE, &[], local.path(), None, data);
    assert_eq!(out.status.code(), Some(0));
    let text = String::from_utf8(out.stdout).expect("UTF-8");
    assert_eq!(text, "\x1b[1mEigenes Terminal für Claude Code\x1b[0m\nOpus");
}

fn progress_file(local: &Path, slot: &str) -> std::path::PathBuf {
    local.join("claude-agent-deck").join("state").join(format!("{slot}.progress"))
}

#[test]
fn the_report_program_records_a_plan_and_says_so_in_one_line() {
    let local = tempfile::tempdir().unwrap();
    let out = run(REPORT, &["progress", "plan", "Lesen:1", "Prüfen:3"], local.path(), Some("Q3"), b"");
    assert_eq!((out.status.code(), String::from_utf8_lossy(&out.stdout).trim()), (Some(0), "progress: plan with 2 steps recorded"));
    let out = run(REPORT, &["progress", "done", "1"], local.path(), Some("Q3"), b"");
    assert_eq!((out.status.code(), String::from_utf8_lossy(&out.stdout).trim()), (Some(0), "progress: step 1 done (1 of 2)"));
    let rec: serde_json::Value = serde_json::from_slice(&std::fs::read(progress_file(local.path(), "Q3")).unwrap()).unwrap();
    assert_eq!((rec["steps"][0]["done"].as_bool(), rec["steps"][1]["name"].as_str()), (Some(true), Some("Prüfen")));
    assert!(!local.path().join("claude-agent-deck").join("state").join("Q3.json").exists(), "progress meldet keinen Status");
    assert_eq!(run(REPORT, &["progress", "clear"], local.path(), Some("Q3"), b"").status.code(), Some(0));
    assert!(!progress_file(local.path(), "Q3").exists());
}

#[test]
fn progress_ends_with_exit_zero_whatever_the_arguments_and_without_a_slot_writes_nothing() {
    let local = tempfile::tempdir().unwrap();
    let blocked = local.path().join("datei");
    std::fs::write(&blocked, "x").unwrap();
    let cases: [&[&str]; 8] = [&["progress"], &["progress", "unsinn"], &["progress", "plan"], &["progress", "plan", "a:1", "b"], &["progress", "done", "x"], &["progress", "now"], &["progress", "clear"], &["progress", "done", "1", "2"]];
    for args in cases {
        for (dir, slot) in [(local.path(), None), (blocked.as_path(), Some("Q4"))] {
            let out = run(REPORT, args, dir, slot, &[0xff, 0xfe]);
            assert_eq!(out.status.code(), Some(0), "{args:?} {slot:?}");
            assert!(String::from_utf8_lossy(&out.stdout).starts_with("progress: "), "{args:?} {slot:?}");
        }
    }
    assert!(!local.path().join("claude-agent-deck").exists(), "ohne Slot wird nichts angelegt");
}

#[test]
fn a_status_report_is_untouched_by_the_progress_branch() {
    let local = tempfile::tempdir().unwrap();
    assert_eq!(run(REPORT, &["progress", "plan", "a", "b"], local.path(), Some("Q5"), b"").status.code(), Some(0));
    let plan = std::fs::read(progress_file(local.path(), "Q5")).unwrap();
    for (status, input) in [("thinking", r#"{"hook_event_name": "UserPromptSubmit", "prompt": "los"}"#), ("running", r#"{"hook_event_name": "PreToolUse", "tool_name": "Bash"}"#), ("done", r#"{"hook_event_name": "Stop"}"#), ("idle", r#"{"hook_event_name": "SessionStart", "source": "startup"}"#)] {
        let out = run(REPORT, &[status], local.path(), Some("Q5"), input.as_bytes());
        assert_eq!(out.status.code(), Some(0));
        assert!(out.stdout.is_empty() && out.stderr.is_empty(), "{status}: {:?}", String::from_utf8_lossy(&out.stdout));
        let p = local.path().join("claude-agent-deck").join("state").join("Q5.json");
        let rec: serde_json::Value = serde_json::from_slice(&std::fs::read(p).unwrap()).unwrap();
        assert_eq!(rec["status"], status);
    }
    assert_eq!(std::fs::read(progress_file(local.path(), "Q5")).unwrap(), plan, "ein Status ändert den Plan nicht");
}

#[test]
fn a_session_start_prints_the_rule_only_for_a_deck_agent_when_the_app_asks_for_it() {
    let local = tempfile::tempdir().unwrap();
    let app = local.path().join("claude-agent-deck");
    std::fs::create_dir_all(&app).unwrap();
    let start = r#"{"hook_event_name": "SessionStart", "source": "clear"}"#.as_bytes();
    assert!(run(REPORT, &["idle"], local.path(), Some("Q6"), start).stdout.is_empty(), "ohne Marke");
    std::fs::write(app.join("standby_rule.on"), "").unwrap();
    assert!(run(REPORT, &["idle"], local.path(), None, start).stdout.is_empty(), "ohne Slot");
    assert!(run(REPORT, &["thinking"], local.path(), Some("Q8"), br#"{"hook_event_name": "UserPromptSubmit"}"#).stdout.is_empty());
    assert!(run(REPORT, &["waiting"], local.path(), Some("Q8"), br#"{"hook_event_name": "PermissionRequest"}"#).stdout.is_empty());

    let with_path = |path: &Path| {
        let mut cmd = Command::new(REPORT);
        cmd.arg("idle").env("LOCALAPPDATA", local.path()).env("AGENT_SLOT", "Q6").env("PATH", path);
        let mut child = cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        let _ = child.stdin.take().unwrap().write_all(start);
        child.wait_with_output().unwrap()
    };
    let out = with_path(Path::new(""));
    assert_eq!(out.status.code(), Some(0));
    let on_path = with_path(Path::new(REPORT).parent().unwrap());
    assert!(String::from_utf8_lossy(&on_path.stdout).contains("`deck-report progress plan"), "auf dem PATH reicht der Name");
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).expect("JSON");
    let text = v["hookSpecificOutput"]["additionalContext"].as_str().unwrap();
    assert_eq!(v["hookSpecificOutput"]["hookEventName"], "SessionStart");
    // Der Ordner des Programms liegt nicht auf dem PATH: die Regel nennt den ganzen Pfad.
    let exe = REPORT.replace('\\', "/");
    assert!(text.contains(&format!("{exe} progress plan")) || text.contains(&format!("\"{exe}\" progress plan")), "{text}");
    assert!(!app.join("state").join("Q6.json").exists(), "ein /clear setzt die Kachel nicht zurück");
}
