use std::io::Write;

use serde_json::json;

use super::*;

fn user(text: &str) -> String {
    json!({"type": "user", "message": {"role": "user", "content": text}}).to_string() + "\n"
}

fn edit(file: &str) -> String {
    json!({"type": "assistant", "cwd": "C:/Repos", "message": {"content": [{"type": "tool_use", "name": "Edit", "input": {"file_path": file}}]}}).to_string() + "\n"
}

fn append(path: &Path, text: &str) {
    std::fs::OpenOptions::new().append(true).create(true).open(path).unwrap().write_all(text.as_bytes()).unwrap();
}

#[test]
fn reading_in_pieces_finds_the_same_as_reading_the_whole_chat_at_once() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("s.jsonl");
    let mut scan = RefScan::default();
    let mut last = Default::default();
    for i in 0..60 {
        append(&path, &user(&format!("Schritt {i} zu PROJ-{} und PR #{}", 10 + i % 3, 40 + i % 4)));
        append(&path, &edit(&format!("C:/Repos/wt/{}-ui/a.ts", if i < 15 { 4100 } else { 4102 })));
        last = scan.advance(&path, Some("PROJ")).unwrap();
    }
    let whole = RefScan::default().advance(&path, Some("PROJ")).unwrap();
    assert_eq!(last.0, whole.0);
    assert_eq!(last.1, whole.1);
    assert_eq!(last.0.ticket, "PROJ-10");
    assert!(last.1.unwrap().dir.ends_with("4102-ui"), "der worktree von jetzt schlägt den von vorhin");
}

#[test]
fn a_half_written_line_counts_once_it_is_complete() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("s.jsonl");
    let line = user("mach PROJ-7");
    let (head, tail) = line.split_at(20);
    append(&path, head);
    let mut scan = RefScan::default();
    assert_eq!(scan.advance(&path, Some("PROJ")).unwrap().0.ticket, "");
    append(&path, tail);
    assert_eq!(scan.advance(&path, Some("PROJ")).unwrap().0.ticket, "PROJ-7");
}

#[test]
fn a_rewritten_file_or_another_project_starts_over() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("s.jsonl");
    append(&path, &user("Ticket 4116 und noch viel mehr Text dahinter"));
    let mut scan = RefScan::default();
    assert_eq!(scan.advance(&path, Some("PROJ")).unwrap().0.ticket, "PROJ-4116");
    assert_eq!(scan.advance(&path, Some("DEMO")).unwrap().0.ticket, "DEMO-4116");
    std::fs::write(&path, user("DEMO-9001")).unwrap();
    assert_eq!(scan.advance(&path, Some("DEMO")).unwrap().0.ticket, "DEMO-9001");
}
