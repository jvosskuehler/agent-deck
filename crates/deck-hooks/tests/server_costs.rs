//! Der Server meldet den Verbrauch aller Transcripts, auch ohne Sitzung dieses Decks.
#![cfg(unix)]

mod server_support;

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;

use deck_core::remote::proto::{CostPiece, ToDeck, ToServer, encode};
use deck_hooks::server::costs::Costs;
use server_support::*;

fn answer(id: &str) -> String {
    format!("{}\n", serde_json::json!({"type": "assistant", "timestamp": "2026-12-26T09:00:00Z", "cwd": "/r/wt/7-x", "message": {"id": id, "model": "claude-opus-5-6", "content": [{"type": "text", "text": "geheim"}], "usage": {"input_tokens": 1}}}))
}

fn pieces(c: &mut Costs) -> Vec<CostPiece> {
    let got = std::cell::RefCell::new(Vec::new());
    assert!(c.pass(&|p| {
        got.borrow_mut().extend(p);
        true
    }));
    got.into_inner()
}

#[test]
fn only_what_is_new_and_whole_is_sent() {
    let d = tempfile::tempdir().unwrap();
    let (main, sub) = (d.path().join("-r/s.jsonl"), d.path().join("-r/s/subagents/agent-1.jsonl"));
    fs::create_dir_all(sub.parent().unwrap()).unwrap();
    fs::write(&main, format!("{}{}{{\"halb", answer("a"), answer("a"))).unwrap();
    fs::write(&sub, "{\"type\":\"user\"}\n").unwrap();
    let mut c = Costs::new(d.path().into(), BTreeMap::new());
    let mut first = pieces(&mut c);
    first.sort_by(|a, b| a.path.cmp(&b.path));
    let whole = 2 * answer("a").len() as u64;
    assert_eq!(first.iter().map(|p| (p.path.as_str(), p.to, p.lines.lines().count())).collect::<Vec<_>>(), [("-r/s.jsonl", whole, 1), ("-r/s/subagents/agent-1.jsonl", 16, 0)]);
    assert!(!first[0].lines.contains("geheim"));
    assert!(pieces(&mut c).is_empty());

    // Eine neue Verbindung beginnt beim Stand des Laptops; eine kürzere Datei von vorn.
    let mut again = Costs::new(d.path().into(), BTreeMap::from([("-r/s.jsonl".into(), whole), ("-r/s/subagents/agent-1.jsonl".into(), 99)]));
    assert_eq!(pieces(&mut again).iter().map(|p| p.to).collect::<Vec<_>>(), [16]);
}

#[test]
fn much_at_once_comes_in_parts_without_a_gap() {
    let d = tempfile::tempdir().unwrap();
    let all: String = (0..3000).map(|i| answer(&format!("m{i}"))).collect();
    fs::write(d.path().join("a.jsonl"), &all).unwrap();
    let parts = pieces(&mut Costs::new(d.path().into(), BTreeMap::new()));
    assert!(parts.len() > 1);
    assert_eq!(parts.iter().map(|p| p.lines.lines().count()).sum::<usize>(), 3000);
    assert_eq!(parts.last().unwrap().to, all.len() as u64);
}

#[test]
fn the_feed_reports_costs_once_the_laptop_asks() {
    let b = Box_::new();
    let dir = b.home().join(".claude/projects/-r");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("s.jsonl"), answer("a")).unwrap();
    let mut f = Feed::open(&b, ToServer::Start { deck: "d1".into(), repos_root: b.home().join("repos").to_string_lossy().into_owned(), files: BTreeMap::new(), logs: BTreeMap::new() });
    f.stdin.write_all(encode(&ToServer::Costs { seen: BTreeMap::new() }).as_bytes()).unwrap();
    let m = f.until("Kosten", |m| matches!(m, ToDeck::Costs { .. }));
    let ToDeck::Costs { pieces } = m else { unreachable!() };
    assert_eq!((pieces.len(), pieces[0].path.as_str(), pieces[0].to), (1, "-r/s.jsonl", answer("a").len() as u64));
}
