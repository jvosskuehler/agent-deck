use super::*;

fn lines(parts: &[&str]) -> Vec<u8> {
    parts.iter().flat_map(|p| format!("{p}\n").into_bytes()).collect()
}

#[test]
fn a_closed_chat_gets_the_deck_title_as_ai_title() {
    let tail = lines(&[r#"{"type":"ai-title","aiTitle":"Geburtstagsfeier","sessionId":"s"}"#, r#"{"type":"cost-state"}"#]);
    let line = line_to_append(&tail, "s", "Katze: Feier planen").unwrap();
    assert_eq!(line, "{\"type\":\"ai-title\",\"aiTitle\":\"Katze: Feier planen\",\"sessionId\":\"s\"}\n");
}

#[test]
fn a_title_already_at_the_end_is_not_written_again() {
    let tail = lines(&[r#"{"type":"ai-title","aiTitle":"Alt","sessionId":"s"}"#, r#"{"type":"ai-title","aiTitle":"Katze: Feier planen","sessionId":"s"}"#]);
    assert_eq!(line_to_append(&tail, "s", "Katze: Feier planen"), None);
}

#[test]
fn only_the_last_ai_title_counts() {
    let tail = lines(&[r#"{"type":"ai-title","aiTitle":"Katze: Feier planen","sessionId":"s"}"#, r#"{"type":"ai-title","aiTitle":"Von Claude Code","sessionId":"s"}"#]);
    assert!(line_to_append(&tail, "s", "Katze: Feier planen").is_some());
}

#[test]
fn a_rename_or_branch_title_is_left_alone() {
    let renamed = lines(&[r#"{"type":"custom-title","customTitle":"Mein Name","sessionId":"s"}"#, r#"{"type":"ai-title","aiTitle":"KI","sessionId":"s"}"#]);
    assert_eq!(line_to_append(&renamed, "s", "Katze: Feier planen"), None);
}

#[test]
fn the_words_in_a_message_are_no_title_entry() {
    let tail = lines(&[r#"{"type":"user","message":{"content":"steht da \"custom-title\"?"}}"#]);
    assert!(line_to_append(&tail, "s", "Katze: Feier planen").is_some());
}

#[test]
fn a_cut_first_line_is_skipped() {
    let tail = b"tle\",\"customTitle\":\"abgeschnitten\"}\n{\"type\":\"ai-title\",\"aiTitle\":\"KI\"}\n";
    assert!(line_to_append(tail, "s", "Katze: Feier planen").is_some());
}

#[test]
fn without_a_deck_title_nothing_is_written() {
    assert_eq!(line_to_append(b"", "s", "  "), None);
    assert_eq!(line_to_append(b"", "", "Katze: Feier planen"), None);
}

#[test]
fn a_running_session_is_read_from_its_file() {
    let file = br#"{"pid":97452,"sessionId":"a17a483b","kind":"interactive"}"#;
    assert_eq!(running_session(file).as_deref(), Some("a17a483b"));
    assert_eq!(running_session(b"kaputt"), None);
}

#[test]
fn only_a_rename_is_an_own_name() {
    let ai = r#"{"type":"ai-title","aiTitle":"KI","sessionId":"s"}"#;
    let named = |n: &str| format!(r#"{{"type":"custom-title","customTitle":"{n}","sessionId":"s"}}"#);
    assert!(!has_own_name(&lines(&[ai])));
    assert!(has_own_name(&lines(&[&named("Mein Name"), ai])), "auch wenn danach noch ein automatischer kommt");
    assert!(!has_own_name(&lines(&[&named("Alter Titel (Branch 2)"), ai])));
    assert!(has_own_name(&lines(&[&named("Alter Titel (Branch)"), &named("Mein Name")])), "der letzte zählt");
}
