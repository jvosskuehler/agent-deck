//! „Letzte Sessions“ im Menü der ＋-Karte (`recent_sessions.rs`). Die Zeilen haben die Form,
//! die Claude Code 2.1.3xx schreibt (gekürzt): Kopf mit Metadaten, `cwd` erst an der
//! ersten Nachricht, Titel als `ai-title` bzw. nach `/rename` als `custom-title`.

use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime};

use deck_core::recent_sessions::{RecentSession, label, read_meta, recent};
use serde_json::{Value, json};

const A: &str = "0a1b2c3d-0000-4000-8000-00000000000a";
const B: &str = "0a1b2c3d-0000-4000-8000-00000000000b";
const C: &str = "0a1b2c3d-0000-4000-8000-00000000000c";

fn lines(vals: &[Value]) -> String {
    vals.iter().map(|v| v.to_string() + "\n").collect()
}

fn user(cwd: &str, content: Value) -> Value {
    json!({"type": "user", "isSidechain": false, "cwd": cwd, "message": {"role": "user", "content": content}})
}

fn head(cwd: &str, prompt: &str) -> String {
    lines(&[
        json!({"type": "permission-mode", "permissionMode": "auto", "sessionId": A}),
        json!({"type": "file-history-snapshot", "messageId": "x", "snapshot": {}}),
        user(cwd, json!(prompt)),
    ])
}

#[test]
fn the_title_rename_wins_over_the_deck_title_and_the_deck_title_over_claudes_own() {
    let h = head("/home/dev/repos/api", "Fix the login bug");
    let tail = lines(&[
        json!({"type": "ai-title", "aiTitle": "Login bug fix"}),
        json!({"type": "custom-title", "customTitle": "Login (renamed)"}),
    ]);
    let m = read_meta(&h, &tail, Some("Auth: Login")).unwrap();
    assert_eq!(m.cwd, "/home/dev/repos/api");
    assert_eq!(m.title, "Login (renamed)");

    let tail = lines(&[json!({"type": "ai-title", "aiTitle": "Login bug fix"})]);
    assert_eq!(read_meta(&h, &tail, Some("Auth: Login")).unwrap().title, "Auth: Login");
    assert_eq!(read_meta(&h, &tail, None).unwrap().title, "Login bug fix");
}

#[test]
fn the_latest_claude_title_counts_and_it_may_already_stand_in_the_head() {
    let h = head("/r", "x") + &lines(&[json!({"type": "ai-title", "aiTitle": "Early"})]);
    assert_eq!(read_meta(&h, "", None).unwrap().title, "Early");
    let tail = lines(&[json!({"type": "ai-title", "aiTitle": "Old"}), json!({"type": "ai-title", "aiTitle": "New"})]);
    assert_eq!(read_meta(&h, &tail, None).unwrap().title, "New");
}

#[test]
fn without_any_title_the_first_typed_prompt_names_the_session_skipping_command_noise() {
    let h = lines(&[
        user("C:\\Repos\\web", json!("<local-command-caveat>Caveat</local-command-caveat>")),
        user("C:\\Repos\\web", json!([{"type": "tool_result", "content": "ok"}])),
        user("C:\\Repos\\web", json!([{"type": "text", "text": "  Build the\n settings page  "}])),
    ]);
    let m = read_meta(&h, "", None).unwrap();
    assert_eq!(m.title, "Build the settings page");
    assert_eq!(m.cwd, "C:\\Repos\\web");
}

#[test]
fn a_session_without_folder_or_without_anything_typed_is_not_offered() {
    // Kein cwd: `--resume` fände die Session nicht.
    let no_cwd = lines(&[json!({"type": "user", "message": {"content": "hi"}})]);
    assert!(read_meta(&no_cwd, "", None).is_none());
    // Nur geöffnet und wieder zu: nichts, was man fortsetzen möchte.
    let empty = lines(&[user("/r", json!("<command-name>/exit</command-name>"))]);
    assert!(read_meta(&empty, "", None).is_none());
}

#[test]
fn a_line_cut_by_the_read_window_is_skipped_not_fatal() {
    let mut h = head("/r", "Real prompt");
    h.push_str("{\"type\":\"user\",\"cwd\":\"/r\",\"message\":{\"content\":\"cut");
    let tail = format!("aiTitle\":\"broken\"}}\n{}", lines(&[json!({"type": "ai-title", "aiTitle": "Whole"})]));
    assert_eq!(read_meta(&h, &tail, None).unwrap().title, "Whole");
}

#[test]
fn the_menu_label_is_title_and_folder_short_and_safe_for_a_native_menu() {
    let s = |title: &str, cwd: &str| RecentSession { id: A.into(), cwd: cwd.into(), title: title.into(), ts: 0.0 };
    assert_eq!(label(&s("Fix login", "/home/dev/repos/api")), "Fix login · api");
    assert_eq!(label(&s("Fix login", "C:\\Repos\\web\\")), "Fix login · web");
    // `&` wäre im Windows-Menü ein Kürzel und verschwände.
    assert_eq!(label(&s("R&D notes", "/r/x")), "R&&D notes · x");
    let long = "a".repeat(80);
    let l = label(&s(&long, "/r/x"));
    assert!(l.starts_with(&"a".repeat(57)) && l.contains("… · x"), "{l}");
}

fn write_session(projects: &Path, project: &str, id: &str, body: &str, age_s: u64) {
    let dir = projects.join(project);
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{id}.jsonl"));
    fs::write(&path, body).unwrap();
    let t = SystemTime::now() - Duration::from_secs(age_s);
    fs::File::options().write(true).open(&path).unwrap().set_modified(t).unwrap();
}

#[test]
fn recent_lists_the_newest_sessions_first_without_the_open_ones_and_takes_deck_titles() {
    let tmp = tempfile::tempdir().unwrap();
    let (projects, summaries) = (tmp.path().join("projects"), tmp.path().join("summaries"));
    write_session(&projects, "-r-api", A, &head("/r/api", "Old work"), 300);
    write_session(&projects, "-r-web", B, &head("/r/web", "Newest work"), 10);
    write_session(&projects, "-r-web", C, &head("/r/web", "Open in the deck"), 5);
    // Kein UUID-Name (etwa Reste anderer Werkzeuge): nie angeboten, `--resume` bekäme ihn ungeprüft.
    write_session(&projects, "-r-web", "notes", &head("/r/web", "x"), 1);
    // Ordner einer Session (Subagenten) zählen nicht.
    fs::create_dir_all(projects.join("-r-web").join(B)).unwrap();
    fs::create_dir_all(&summaries).unwrap();
    fs::write(summaries.join(format!("{A}.json")), json!({"title": "API: cleanup"}).to_string()).unwrap();

    let open: HashSet<String> = [C.to_string()].into();
    let got = recent(&projects, &summaries, &open, 10);
    let ids: Vec<&str> = got.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids, [B, A]);
    assert_eq!(got[0].title, "Newest work");
    assert_eq!(got[1].title, "API: cleanup");
    assert!(got[0].ts > got[1].ts);

    assert_eq!(recent(&projects, &summaries, &open, 1).len(), 1);
    assert!(recent(&tmp.path().join("missing"), &summaries, &open, 10).is_empty());
}

/// Probelauf gegen echte Transcripts, nur lesend:
/// `DECK_PROJECTS=<projects-Ordner> cargo test -p deck-core --test recent_sessions -- --ignored --nocapture`.
#[test]
#[ignore]
fn real_transcripts() {
    let projects = std::env::var("DECK_PROJECTS").map(std::path::PathBuf::from).unwrap_or_else(|_| deck_core::claude::summary_cache::projects_dir());
    let t = std::time::Instant::now();
    let got = recent(&projects, Path::new("-"), &HashSet::new(), deck_core::recent_sessions::RECENT_MAX);
    for s in &got {
        println!("{}  {}", s.id, label(s));
    }
    println!("{} Sessions in {:?}", got.len(), t.elapsed());
}
