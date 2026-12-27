//! Die Regel zum Fortschritt beim SessionStart: nur für Deck-Agenten, nur auf Wunsch der
//! App, und mit einem Aufruf, der in der Shell des Agenten läuft.

use std::ffi::OsStr;
use std::path::Path;

use deck_core::paths::STANDBY_RULE_FILE;
use deck_hooks::env::HookEnv;
use deck_hooks::session_rule::{agent_command, output, rule_text};
use serde_json::{Map, Value, json};

fn env_in(dir: &Path, slot: Option<&str>) -> HookEnv {
    HookEnv {
        state_dir: dir.join("state"),
        app_dir: dir.to_path_buf(),
        claude_settings: dir.join("settings.json"),
        agent_slot: slot.map(String::from),
        cwd: None,
        now: 1000.0,
        wsl: None,
        on_server: false,
        account: None,
        account_id: None,
        previous_line_timeout: std::time::Duration::from_secs(15),
    }
}

fn event(name: &str, source: &str) -> Map<String, Value> {
    json!({"hook_event_name": name, "source": source}).as_object().unwrap().clone()
}

fn wanted(dir: &Path) {
    std::fs::write(dir.join(STANDBY_RULE_FILE), "").unwrap();
}

#[test]
fn the_rule_goes_out_as_session_start_context_in_valid_ascii_json() {
    let dir = tempfile::tempdir().unwrap();
    wanted(dir.path());
    let out = output(&env_in(dir.path(), Some("A1")), &event("SessionStart", "startup"), "C:/Users/Jörg/bin/deck-report.exe").unwrap();
    assert!(out.is_ascii() && !out.contains('\n'), "{out}");
    let v: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["hookSpecificOutput"]["hookEventName"], "SessionStart");
    let text = v["hookSpecificOutput"]["additionalContext"].as_str().unwrap();
    assert_eq!(text, rule_text("C:/Users/Jörg/bin/deck-report.exe"));
    assert!(text.starts_with("Agent Deck progress: when you start work"));
    assert!(text.contains(r#"`C:/Users/Jörg/bin/deck-report.exe progress plan "<step>:<weight>" …`"#), "{text}");
    assert!(text.ends_with("Never wait or poll just to report progress."));
    assert_eq!(v.as_object().unwrap().len(), 1, "keine Entscheidung, kein weiteres Feld");
}

#[test]
fn every_session_start_carries_the_rule_because_clear_and_compact_drop_it() {
    let dir = tempfile::tempdir().unwrap();
    wanted(dir.path());
    let env = env_in(dir.path(), Some("A1"));
    for source in ["startup", "resume", "clear", "compact"] {
        assert!(output(&env, &event("SessionStart", source), "deck-report").is_some(), "{source}");
    }
}

#[test]
fn nothing_is_printed_without_the_marker_file_without_a_slot_or_for_another_event() {
    let dir = tempfile::tempdir().unwrap();
    let start = event("SessionStart", "startup");
    assert_eq!(output(&env_in(dir.path(), Some("A1")), &start, "deck-report"), None, "die App will die Regel nicht");
    wanted(dir.path());
    assert_eq!(output(&env_in(dir.path(), None), &start, "deck-report"), None, "keine Session des Decks");
    for name in ["UserPromptSubmit", "PreToolUse", "PermissionRequest", "PostToolUse", "Notification", "Stop", ""] {
        assert_eq!(output(&env_in(dir.path(), Some("A1")), &event(name, "startup"), "deck-report"), None, "{name}");
    }
    assert_eq!(output(&env_in(dir.path(), Some("A1")), &Map::new(), "deck-report"), None, "kaputtes stdin");
}

#[test]
fn the_marker_file_lies_in_the_app_folder_not_among_the_slot_files() {
    let dir = tempfile::tempdir().unwrap();
    let env = env_in(dir.path(), Some("A1"));
    std::fs::create_dir_all(&env.state_dir).unwrap();
    std::fs::write(env.state_dir.join(STANDBY_RULE_FILE), "").unwrap();
    assert_eq!(output(&env, &event("SessionStart", "startup"), "deck-report"), None);
}

#[test]
fn the_agent_gets_the_full_path_unless_the_folder_is_on_the_path() {
    let none = |_: &str| None;
    let exe = Path::new(r"C:\Users\dev\AppData\Local\claude-agent-deck\bin\deck-report.exe");
    let full = "C:/Users/dev/AppData/Local/claude-agent-deck/bin/deck-report.exe";
    assert_eq!(agent_command(Some(exe), None, none), full);
    let elsewhere = std::env::join_paths([Path::new("/usr/bin"), Path::new("/somewhere/else")]).unwrap();
    assert_eq!(agent_command(Some(exe), Some(&elsewhere), none), full);
    let with_bin = std::env::join_paths([Path::new("/usr/bin"), exe.parent().unwrap()]).unwrap();
    assert_eq!(agent_command(Some(exe), Some(&with_bin), none), "deck-report");
    assert_eq!(agent_command(None, Some(OsStr::new("")), none), "deck-report", "ohne eigenen Pfad bleibt nur der Name");
}

#[test]
fn a_path_is_quoted_only_when_the_shell_needs_it() {
    let none = |_: &str| None;
    // Ohne Anführungszeichen läuft derselbe Aufruf in bash und PowerShell.
    assert_eq!(agent_command(Some(Path::new(r"C:\Users\Jörg\bin\deck-report.exe")), None, none), "C:/Users/Jörg/bin/deck-report.exe");
    assert_eq!(agent_command(Some(Path::new(r"C:\Users\Max Muster\bin\deck-report.exe")), None, none), "\"C:/Users/Max Muster/bin/deck-report.exe\"");
}

#[test]
fn an_agent_in_wsl_gets_the_path_as_its_distro_sees_it() {
    let w = deck_core::wsl::Wsl::new("Ubuntu", "", "/mnt/");
    let exe = Path::new(r"C:\Users\dev\AppData\Local\claude-agent-deck\bin\deck-report.exe");
    assert_eq!(agent_command(Some(exe), None, |p| w.to_linux(p)), "/mnt/c/Users/dev/AppData/Local/claude-agent-deck/bin/deck-report.exe");
    assert_eq!(agent_command(Some(Path::new("/home/dev/.agent-deck/bin/deck-report")), None, |_| None), "/home/dev/.agent-deck/bin/deck-report");
}

#[test]
fn a_chat_that_moved_to_the_server_hears_it_with_or_without_the_rule() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(deck_core::remote::moving::NOTE), "Der Chat läuft jetzt dort.").unwrap();
    let said = || {
        let out = output(&env_in(dir.path(), Some("A1")), &event("SessionStart", "resume"), "deck-report").unwrap();
        serde_json::from_str::<Value>(&out).unwrap()["hookSpecificOutput"]["additionalContext"].as_str().unwrap().to_string()
    };
    assert_eq!(said(), "Der Chat läuft jetzt dort.");
    wanted(dir.path());
    assert_eq!(said(), format!("{}\n\nDer Chat läuft jetzt dort.", rule_text("deck-report")));
}

#[test]
fn a_chat_hears_of_the_other_side_only_where_there_is_one() {
    let dir = tempfile::tempdir().unwrap();
    let start = event("SessionStart", "startup");
    let text = |app: &Path, cmd: &str| output(&env_in(app, Some("A1")), &start, cmd);
    assert_eq!(text(dir.path(), "deck-report"), None);
    deck_core::chats::post::Post::new(dir.path().join("chats")).set_there(&[]).unwrap();
    let laptop = text(dir.path(), "C:/x/deck-report.exe").unwrap();
    assert!(laptop.contains("`C:/x/deck-chat.exe list`") && laptop.contains("runs on the laptop"), "{laptop}");

    // Auf dem Server liegt der Ordner neben denen der Sitzungen.
    let server = dir.path().join("base/sessions/d1-A1-1");
    std::fs::create_dir_all(&server).unwrap();
    assert_eq!(text(&server, "deck-report"), None);
    std::fs::create_dir_all(dir.path().join("base/chats/d1")).unwrap();
    assert!(text(&server, "deck-report").unwrap().contains("`deck-chat list`"));
}
