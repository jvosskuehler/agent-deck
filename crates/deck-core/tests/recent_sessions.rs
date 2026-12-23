//! „Letzte Sessions“ im Menü der ＋-Karte (`recent_sessions.rs`). Die Zeilen haben die Form,
//! die Claude Code 2.1.3xx schreibt (gekürzt): Kopf mit Metadaten, `cwd` erst an der
//! ersten Nachricht, Titel als `ai-title` bzw. nach `/rename` als `custom-title`.

use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime};

use deck_core::recent_sessions::{RecentCache, RecentSession, label, merged, read_meta, recent};
use deck_core::restore::Env;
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
    let s = |title: &str, cwd: &str| RecentSession { id: A.into(), cwd: cwd.into(), title: title.into(), ts: 0.0, env: Env::Wsl };
    assert_eq!(label(&s("Fix login", "/home/dev/repos/api"), Env::Wsl), "Fix login · api");
    assert_eq!(label(&s("Fix login", "C:\\Repos\\web\\"), Env::Wsl), "Fix login · web");
    // `&` wäre im Windows-Menü ein Kürzel und verschwände.
    assert_eq!(label(&s("R&D notes", "/r/x"), Env::Wsl), "R&&D notes · x");
    let long = "a".repeat(80);
    let l = label(&s(&long, "/r/x"), Env::Wsl);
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
    let got = recent(&mut RecentCache::default(), Env::Windows, &projects, &summaries, &open, 10);
    let ids: Vec<&str> = got.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids, [B, A]);
    assert_eq!(got[0].title, "Newest work");
    assert_eq!(got[1].title, "API: cleanup");
    assert!(got[0].ts > got[1].ts);

    assert_eq!(recent(&mut RecentCache::default(), Env::Windows, &projects, &summaries, &open, 1).len(), 1);
    assert!(recent(&mut RecentCache::default(), Env::Windows, &tmp.path().join("missing"), &summaries, &open, 10).is_empty());
}

#[test]
fn a_session_from_the_other_environment_says_so_and_both_lists_become_one_by_age() {
    let s = |id: &str, ts: f64, env: Env| RecentSession { id: id.into(), cwd: "C:\\Repos\\web".into(), title: "Fix".into(), ts, env };
    assert_eq!(label(&s(A, 1.0, Env::Windows), Env::Wsl), "Fix · web · Windows");
    assert_eq!(label(&s(A, 1.0, Env::Wsl), Env::Windows), "Fix · web · WSL");
    let all = merged(vec![vec![s(A, 30.0, Env::Wsl), s(C, 10.0, Env::Wsl)], vec![s(B, 20.0, Env::Windows)]]);
    assert_eq!(all.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), [A, B, C]);
}

#[test]
fn an_unchanged_transcript_is_not_read_again_but_a_new_deck_title_still_counts() {
    let tmp = tempfile::tempdir().unwrap();
    let (projects, summaries) = (tmp.path().join("projects"), tmp.path().join("summaries"));
    write_session(&projects, "-r-api", A, &head("/r/api", "First"), 300);
    let path = projects.join("-r-api").join(format!("{A}.jsonl"));
    let at = fs::metadata(&path).unwrap().modified().unwrap();
    let mut cache = RecentCache::default();
    let mut title = || recent(&mut cache, Env::Wsl, &projects, &summaries, &HashSet::new(), 10)[0].title.clone();
    assert_eq!(title(), "First");
    // Anderer Inhalt, gleiche Zeit: käme er an, wäre die Datei neu gelesen worden.
    fs::write(&path, head("/r/api", "Second")).unwrap();
    fs::File::options().write(true).open(&path).unwrap().set_modified(at).unwrap();
    assert_eq!(title(), "First");
    fs::create_dir_all(&summaries).unwrap();
    fs::write(summaries.join(format!("{A}.json")), json!({"title": "Deck title"}).to_string()).unwrap();
    assert_eq!(title(), "Deck title");
    fs::remove_file(summaries.join(format!("{A}.json"))).unwrap();
    fs::File::options().write(true).open(&path).unwrap().set_modified(at + Duration::from_secs(5)).unwrap();
    assert_eq!(title(), "Second", "geändert: neu gelesen");
}

/// Probelauf gegen echte Transcripts, nur lesend:
/// `DECK_PROJECTS=<projects-Ordner> cargo test -p deck-core --test recent_sessions -- --ignored --nocapture`.
#[test]
#[ignore]
fn real_transcripts() {
    let projects = std::env::var("DECK_PROJECTS").map(std::path::PathBuf::from).unwrap_or_else(|_| deck_core::claude::summary_cache::projects_dir());
    let t = std::time::Instant::now();
    let got = recent(&mut RecentCache::default(), Env::Windows, &projects, Path::new("-"), &HashSet::new(), deck_core::recent_sessions::RECENT_MAX);
    for s in &got {
        println!("{}  {}", s.id, label(s, Env::Windows));
    }
    println!("{} Sessions in {:?}", got.len(), t.elapsed());
}
