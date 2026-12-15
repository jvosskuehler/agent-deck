use super::*;

const SID: &str = "49bda6e8-d731-4626-9ac8-c078fda031f2";

struct Setup {
    _dir: tempfile::TempDir,
    titles: ResumeTitles,
    transcript: PathBuf,
    sessions: PathBuf,
    summaries: PathBuf,
}

fn setup(deck_title: &str) -> Setup {
    let dir = tempfile::tempdir().unwrap();
    let (summaries, projects, sessions) = (dir.path().join("summaries"), dir.path().join("projects"), dir.path().join("sessions"));
    for d in [&summaries, &projects.join("C--proj"), &sessions] {
        fs::create_dir_all(d).unwrap();
    }
    fs::write(summaries.join(format!("{SID}.json")), format!(r#"{{"title":"{deck_title}","summary":"x"}}"#)).unwrap();
    fs::write(summaries.join("areas.json"), "{}").unwrap();
    let transcript = projects.join("C--proj").join(format!("{SID}.jsonl"));
    fs::write(&transcript, format!("{{\"type\":\"ai-title\",\"aiTitle\":\"Von Claude Code\",\"sessionId\":\"{SID}\"}}\n")).unwrap();
    let titles = ResumeTitles::new(summaries.clone(), projects, sessions.clone());
    Setup { _dir: dir, titles, transcript, sessions, summaries }
}

fn ai_titles(path: &Path) -> Vec<String> {
    fs::read_to_string(path)
        .unwrap()
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter_map(|v| v.get("aiTitle").and_then(Value::as_str).map(str::to_owned))
        .collect()
}

#[test]
fn a_closed_chat_gets_the_deck_title_once() {
    let mut s = setup("Katze: Feier planen");
    assert_eq!(s.titles.pass(SystemTime::now(), &|_| {}), vec![SID.to_string()]);
    assert!(s.titles.pass(SystemTime::now(), &|_| {}).is_empty());
    assert_eq!(ai_titles(&s.transcript), ["Von Claude Code", "Katze: Feier planen"]);
}

#[test]
fn a_running_chat_is_left_until_it_is_closed() {
    let mut s = setup("Katze: Feier planen");
    let marker = s.sessions.join("4711.json");
    fs::write(&marker, format!(r#"{{"pid":4711,"sessionId":"{SID}"}}"#)).unwrap();
    assert!(s.titles.pass(SystemTime::now(), &|_| {}).is_empty());
    fs::remove_file(marker).unwrap();
    assert_eq!(s.titles.pass(SystemTime::now(), &|_| {}).len(), 1);
}

#[test]
fn claude_codes_own_title_after_a_resume_is_overwritten_again() {
    let mut s = setup("Katze: Feier planen");
    s.titles.pass(SystemTime::now(), &|_| {});
    let mut f = fs::OpenOptions::new().append(true).open(&s.transcript).unwrap();
    writeln!(f, "{{\"type\":\"ai-title\",\"aiTitle\":\"Neu von Claude Code\",\"sessionId\":\"{SID}\"}}").unwrap();
    assert_eq!(s.titles.pass(SystemTime::now(), &|_| {}).len(), 1);
    assert_eq!(ai_titles(&s.transcript).last().map(String::as_str), Some("Katze: Feier planen"));
}

#[test]
fn a_cache_without_title_writes_nothing() {
    let mut s = setup("Katze: Feier planen");
    fs::write(s.summaries.join(format!("{SID}.json")), r#"{"summary":"x"}"#).unwrap();
    assert!(s.titles.pass(SystemTime::now(), &|_| {}).is_empty());
    assert_eq!(ai_titles(&s.transcript), ["Von Claude Code"]);
}

#[test]
fn old_caches_are_ignored() {
    let mut s = setup("Katze: Feier planen");
    let later = SystemTime::now() + Duration::from_secs(15 * 86_400);
    assert!(s.titles.pass(later, &|_| {}).is_empty());
}
