//! Wann abgeglichen wird und was der Hub dabei fragt.

use deck_core::remote::proto::ToDeck;
use deck_core::remote::sync::ANSWER;
use deck_core::remote::sync::ask::{Ask, Bring, Port, Want};
use deck_core::remote::view::SyncNoteKind;

use super::*;
use crate::remote::sync::files::Layout;

fn synced() -> World {
    let w = World::new(false);
    for (word, answer) in [("sync-look", r#"{"files":{},"texts":{}}"#), ("sync-put", r#"{"skipped":[]}"#), ("repos", r#"{"cloned":[],"failed":[["alt","Exit 1"]]}"#), ("bring", "null"), ("known", "[]")] {
        w.ssh.answers.lock().unwrap().insert(word, format!("{ANSWER}{answer}\n"));
    }
    let home = w.dir.path().join("home");
    let root = w.dir.path().join("Repos");
    std::fs::create_dir_all(home.join(".claude")).unwrap();
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(home.join(".claude").join("CLAUDE.md"), "x").unwrap();
    let s = |p: &std::path::Path| p.to_string_lossy().into_owned();
    w.hub.set_sync(Some(Layout::new(home.join(".claude"), s(&home), s(&root), w.remote.clone(), vec![])));
    w.hub.configure(Some(w.remote.clone()), "d1", true);
    w
}

fn up(w: &World) -> Far {
    let far = w.far();
    far.say(ToDeck::Hello { v: 1, now: unix_now() });
    wait("abgeglichen", || w.hub.sync_view().last.is_some());
    far
}

#[test]
fn a_connection_brings_the_sync_and_a_new_memory_there_another_one() {
    let w = synced();
    let far = up(&w);
    assert_eq!((w.ssh.called("sync-look"), w.ssh.called("sync-put")), (1, 1));
    wait("Repos", || w.hub.sync_view().notes.iter().any(|n| n.kind == SyncNoteKind::RepoFailed && n.what == "alt"));
    far.say(ToDeck::Memories { stamp: "neu".into() });
    wait("noch einmal", || w.ssh.called("sync-look") == 2);
    far.say(ToDeck::Memories { stamp: "neu".into() });
    w.hub.sync_now();
    wait("auf Wunsch", || w.ssh.called("sync-look") == 3);
    wait("Repos auch", || w.ssh.called("repos") == 2);
}

#[test]
fn without_an_agent_there_it_connects_by_itself() {
    let w = synced();
    w.hub.configure(Some(w.remote.clone()), "d1", false);
    up(&w);
    assert!(w.hub.sync_view().last.is_some());
}

#[test]
fn a_failing_sync_is_shown_and_goes_away_with_the_next_good_one() {
    let w = synced();
    w.ssh.answers.lock().unwrap().insert("sync-look", "Unsinn".into());
    let far = w.far();
    far.say(ToDeck::Hello { v: 1, now: unix_now() });
    let failed = || w.hub.sync_view().notes.iter().any(|n| n.kind == SyncNoteKind::Failed);
    wait("Fehler", failed);
    assert_eq!(w.hub.sync_view().last, None);
    w.ssh.answers.lock().unwrap().insert("sync-look", format!("{ANSWER}{}\n", r#"{"files":{},"texts":{}}"#));
    w.hub.sync_now();
    wait("wieder gut", || w.hub.sync_view().last.is_some() && !failed());
}

#[test]
fn a_question_from_a_chat_there_is_always_answered_once() {
    let w = synced();
    let far = up(&w);
    let ask = Ask { id: "a1".into(), want: Want::Checkout { path: "gibt/es-nicht".into() } };
    far.say(ToDeck::Ask { ask: ask.clone() });
    far.say(ToDeck::Ask { ask });
    wait("Antwort", || w.ssh.called("bring d1") == 1);
    let calls = w.ssh.calls.lock().unwrap();
    let sent = &calls.iter().find(|c| c.0 == "bring d1").unwrap().1;
    // tar: 512 Byte Kopf, dann der Inhalt bis zu den Nullen.
    let b: Bring = serde_json::from_slice(sent[512..].split(|b| *b == 0).next().unwrap()).unwrap();
    assert!(b.id == "a1" && b.problem.contains("gibt/es-nicht") && b.checkout.is_none());
}

#[test]
fn ports_open_here_only_while_connected_and_never_over_a_taken_one() {
    let w = synced();
    let far = up(&w);
    let mine = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let taken = mine.local_addr().unwrap().port();
    let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let port = |port| Port { port, session: "s".into() };
    far.say(ToDeck::Ports { all: vec![port(taken), port(free)] });
    wait("offen", || w.hub.sync_view().ports == [free]);
    // Der gespielte Tunnel endet sofort, ein zweiter Versuch ist erlaubt.
    assert!(w.ssh.forwards.lock().unwrap().iter().all(|p| *p == free));
    assert!(w.hub.sync_view().notes.iter().any(|n| n.kind == SyncNoteKind::PortBusy && n.what == taken.to_string()));
    *w.ssh.dead.lock().unwrap() = true;
    let _ = far.say.send(vec![]);
    wait("zu", || w.hub.sync_view().ports.is_empty());
}

#[test]
fn switched_off_nothing_is_asked() {
    let w = synced();
    let far = up(&w);
    w.hub.set_sync(None);
    // Was beim Abschalten schon lief, darf noch fertig werden.
    let calls = || w.ssh.calls.lock().unwrap().len();
    let mut before = calls();
    wait("Ruhe", || {
        std::thread::sleep(Duration::from_millis(200));
        let was = std::mem::replace(&mut before, calls());
        was == before
    });
    far.say(ToDeck::Memories { stamp: "neu".into() });
    far.say(ToDeck::Ports { all: vec![Port { port: 1, session: "s".into() }] });
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(w.ssh.calls.lock().unwrap().len(), before);
    assert!(!w.hub.sync_view().on && w.ssh.forwards.lock().unwrap().is_empty());
}
