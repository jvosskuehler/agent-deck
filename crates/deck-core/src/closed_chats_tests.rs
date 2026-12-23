use serde_json::json;

use super::*;
use crate::restore::Shell;
use crate::standby::Side;

fn sid(n: u32) -> String {
    format!("{n:08x}-c282-46f1-afa7-97d71d17b0b9")
}

fn chat(slot: &str, n: u32) -> Chat {
    Chat {
        slot: slot.into(),
        session_id: sid(n),
        block: slot[..1].into(),
        cwd: Some("C:/Repos/x".into()),
        side: Some(Side::Left),
        shell: Some(Shell { pid: 7, created: 1 }),
        ..Chat::default()
    }
}

#[test]
fn the_last_closed_comes_back_first() {
    let mut s = ClosedChats::default();
    s.remember(&chat("A1", 1), 10.0);
    s.remember(&chat("B2", 2), 20.0);
    assert_eq!(s.take_latest(|_| false, |_| true).map(|c| c.slot), Some("B2".into()));
    assert_eq!(s.take_latest(|_| false, |_| true).map(|c| c.slot), Some("A1".into()));
    assert_eq!(s.take_latest(|_| false, |_| true), None);
}

#[test]
fn a_chat_without_conversation_is_not_remembered() {
    let mut s = ClosedChats::default();
    assert!(!s.remember(&Chat { session_id: String::new(), ..chat("A1", 1) }, 1.0));
    assert!(!s.remember(&Chat { session_id: "kaputt".into(), ..chat("A1", 1) }, 1.0));
    assert!(s.chats.is_empty());
}

#[test]
fn the_same_session_closed_again_moves_to_the_top_once() {
    let mut s = ClosedChats::default();
    s.remember(&chat("A1", 1), 1.0);
    s.remember(&chat("A2", 2), 2.0);
    s.remember(&chat("A3", 1), 3.0);
    let slots: Vec<&str> = s.chats.iter().map(|c| c.slot.as_str()).collect();
    assert_eq!(slots, ["A2", "A3"]);
}

#[test]
fn the_stack_keeps_only_the_newest() {
    let mut s = ClosedChats::default();
    for n in 0..(KEEP as u32 + 5) {
        s.remember(&chat("A1", n), f64::from(n));
    }
    assert_eq!(s.chats.len(), KEEP);
    assert_eq!(s.chats[0].session_id, sid(5));
}

#[test]
fn a_session_open_again_is_skipped_and_dropped() {
    let mut s = ClosedChats::default();
    s.remember(&chat("A1", 1), 1.0);
    s.remember(&chat("A2", 2), 2.0);
    let open = sid(2);
    assert_eq!(s.take_latest(|x| x == open, |_| true).map(|c| c.slot), Some("A1".into()));
    assert!(s.chats.is_empty());
}

#[test]
fn the_entry_forgets_shell_and_shelf_and_notes_the_time() {
    let mut s = ClosedChats::default();
    s.remember(&chat("A1", 1), 42.0);
    let c = &s.chats[0];
    assert_eq!((c.shell, c.side, c.closed_at), (None, None, Some(42.0)));
    assert_eq!(c.cwd.as_deref(), Some("C:/Repos/x"));
}

#[test]
fn the_file_round_trips_and_garbage_reads_as_empty() {
    let mut s = ClosedChats::default();
    s.remember(&chat("A1", 1), 1.0);
    assert_eq!(ClosedChats::load(Some(s.to_value())).chats, s.chats);
    assert!(ClosedChats::load(None).chats.is_empty());
    assert!(ClosedChats::load(Some(json!({"version": 99, "chats": []}))).chats.is_empty());
    let mixed = json!({"version": 1, "chats": [{"slot": "A1", "block": "A", "session_id": sid(1)}, {"slot": 5}, {"slot": "A2", "block": "A"}]});
    assert_eq!(ClosedChats::load(Some(mixed)).chats.len(), 1);
}

#[test]
fn a_chat_that_cannot_open_now_stays_and_does_not_block_the_older_ones() {
    use crate::restore::Env;
    let mut s = ClosedChats::default();
    s.remember(&Chat { env: Env::Windows, ..chat("A1", 1) }, 1.0);
    s.remember(&Chat { env: Env::Wsl, ..chat("A2", 2) }, 2.0);
    let windows_only = |c: &Chat| c.env == Env::Windows;
    assert_eq!(s.take_latest(|_| false, windows_only).map(|c| c.slot), Some("A1".into()));
    assert_eq!(s.take_latest(|_| false, windows_only), None);
    assert_eq!(s.take_latest(|_| false, |_| true).map(|c| c.slot), Some("A2".into()));
}
