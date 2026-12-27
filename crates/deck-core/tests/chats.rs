//! Beide Enden der Brücke (`deck_core::chats`) mit echten Dateien und echten Postfächern.
#![cfg(unix)]

use std::io::Read;
use std::os::unix::net::UnixListener;
use std::path::Path;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use deck_core::chats::command::Desk;
use deck_core::chats::exchange::{Exchange, Mail};
use deck_core::chats::post::Post;
use deck_core::chats::roster::Running;
use deck_core::chats::{Chat, Place};
use serde_json::Value;

struct Side {
    post: Post,
    here: Vec<Running>,
    place: Place,
    end: Exchange,
}

fn side(root: &Path, place: Place, here: Vec<Running>) -> Side {
    let post = Post::new(root.join(place.name()));
    Side { end: Exchange::new(post.clone(), place, None), post, here, place }
}

/// Ein Chat mit Postfach; was dort ankommt, liefert der Kanal als Text der Nachricht.
fn chat(root: &Path, id: &str, slot: &str) -> (Running, Receiver<String>) {
    let inbox = root.join(format!("{id}.sock"));
    let l = UnixListener::bind(&inbox).unwrap();
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        for mut c in l.incoming().map_while(Result::ok) {
            let mut s = String::new();
            c.read_to_string(&mut s).unwrap();
            let v: Value = serde_json::from_str(s.lines().last().unwrap()).unwrap();
            let _ = tx.send(v["message"]["content"].as_str().unwrap().to_string());
        }
    });
    let chat = Chat { id: id.into(), slot: Some(slot.into()), title: format!("Chat {slot}"), busy: false };
    (Running { chat, inbox: inbox.to_string_lossy().into_owned(), key: None, bypass: Some(true) }, rx)
}

fn next(rx: &Receiver<String>) -> Option<String> {
    rx.recv_timeout(Duration::from_millis(300)).ok()
}

impl Side {
    fn say(&self, me: &str, args: &[&str], at: f64) -> (i32, String) {
        let desk = Desk { post: self.post.clone(), place: self.place, here: self.here.clone(), me: Some(me.into()), asks_first: false, command: "deck-chat".into(), now: at };
        desk.run(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>(), &mut || Ok("aus stdin".into()))
    }
}

/// Alles hin und her, bis niemand mehr etwas zu sagen hat.
fn settle(a: &mut Side, b: &mut Side, now: f64) {
    let mut to_b = a.end.tick(&a.here, now).unwrap();
    let mut to_a = b.end.tick(&b.here, now).unwrap();
    while !(to_a.is_empty() && to_b.is_empty()) {
        let back: Vec<Mail> = to_b.drain(..).flat_map(|m| b.end.take(m, &b.here).unwrap()).collect();
        let on: Vec<Mail> = to_a.drain(..).flat_map(|m| a.end.take(m, &a.here).unwrap()).collect();
        (to_a, to_b) = (back, on);
    }
}

#[test]
fn a_message_crosses_over_and_the_answer_comes_back() {
    let d = tempfile::tempdir().unwrap();
    let ((one, one_in), (two, two_in)) = (chat(d.path(), "id-one", "A1"), chat(d.path(), "id-two", "B2"));
    let (mut laptop, mut server) = (side(d.path(), Place::Laptop, vec![one]), side(d.path(), Place::Server, vec![two]));
    settle(&mut laptop, &mut server, 1.0);
    let (_, list) = laptop.say("id-one", &["list"], 1.0);
    assert_eq!(list, "A1\tlaptop\tidle\tChat A1  (this chat)\nB2\tserver\tidle\tChat B2");

    // Wie im Betrieb: der Absender wartet, während die Verbindung arbeitet.
    let said = std::thread::scope(|s| {
        let l = Side { post: laptop.post.clone(), here: laptop.here.clone(), place: Place::Laptop, end: Exchange::new(laptop.post.clone(), Place::Laptop, None) };
        let t = s.spawn(move || l.say("id-one", &["send", "b2", "Bist du fertig?"], 2.0));
        while !t.is_finished() {
            settle(&mut laptop, &mut server, 2.0);
            std::thread::sleep(Duration::from_millis(20));
        }
        t.join().unwrap()
    });
    assert!(said.0 == 0 && said.1.starts_with("Delivered to B2 (Chat B2) on the server."), "{said:?}");
    let got = next(&two_in).unwrap();
    assert!(got.contains("Bist du fertig?") && got.contains("deck-chat send A1") && got.contains("from-mode=\"bypass\""), "{got}");
    assert_eq!(next(&two_in), None, "genau einmal");
    assert_eq!(next(&one_in), None);
}

#[test]
fn a_message_waits_for_the_other_side_and_survives_a_cut_without_arriving_twice() {
    let d = tempfile::tempdir().unwrap();
    let ((one, _), (two, two_in)) = (chat(d.path(), "id-one", "A1"), chat(d.path(), "id-two", "B2"));
    let (mut laptop, mut server) = (side(d.path(), Place::Laptop, vec![one]), side(d.path(), Place::Server, vec![two]));
    settle(&mut laptop, &mut server, 1.0);
    laptop.post.down();
    let (code, said) = laptop.say("id-one", &["send", "B2", "-"], 2.0);
    assert!(code == 0 && said.contains("not connected"), "{said}");

    // Zugestellt, aber die Bestätigung geht mit der Verbindung verloren.
    let letters: Vec<Mail> = laptop.end.tick(&laptop.here, 3.0).unwrap();
    assert_eq!(letters.len(), 1);
    for m in letters {
        server.end.take(m, &server.here).unwrap();
    }
    laptop.end = Exchange::new(laptop.post.clone(), Place::Laptop, None);
    settle(&mut laptop, &mut server, 4.0);
    assert!(next(&two_in).unwrap().contains("aus stdin"));
    assert_eq!(next(&two_in), None);
    assert!(laptop.post.waiting().is_empty());
}

#[test]
fn after_an_account_move_the_slot_still_leads_to_the_chat() {
    let d = tempfile::tempdir().unwrap();
    let ((one, _), (two, _old), (mut new, new_in)) = (chat(d.path(), "id-one", "A1"), chat(d.path(), "id-two", "B2"), chat(d.path(), "id-new", "B2"));
    new.chat.title = "Chat B2".into();
    let (mut laptop, mut server) = (side(d.path(), Place::Laptop, vec![one]), side(d.path(), Place::Server, vec![two]));
    settle(&mut laptop, &mut server, 1.0);
    laptop.post.down();
    laptop.say("id-one", &["send", "B2", "hallo"], 2.0);
    server.here = vec![new];
    settle(&mut laptop, &mut server, 3.0);
    assert!(next(&new_in).unwrap().contains("hallo"));
}

#[test]
fn a_sender_who_left_hears_when_it_fails() {
    let d = tempfile::tempdir().unwrap();
    let ((one, one_in), (two, _)) = (chat(d.path(), "id-one", "A1"), chat(d.path(), "id-two", "B2"));
    let (mut laptop, mut server) = (side(d.path(), Place::Laptop, vec![one]), side(d.path(), Place::Server, vec![two]));
    settle(&mut laptop, &mut server, 1.0);
    laptop.post.down();
    laptop.say("id-one", &["send", "B2", "erste"], 2.0);
    server.here.clear();
    settle(&mut laptop, &mut server, 3.0);
    let got = next(&one_in).unwrap();
    assert!(got.contains("CHAT_GONE") && got.contains("erste") && got.contains("cannot be answered"), "{got}");
    // Und wenn die andere Seite einen Tag lang nicht kam.
    laptop.post.set_there(&[Chat { id: "id-two".into(), slot: Some("B2".into()), ..Default::default() }]).unwrap();
    laptop.post.down();
    laptop.say("id-one", &["send", "B2", "zweite"], 10.0);
    laptop.end.tick(&laptop.here, 10.0 + 25.0 * 3600.0).unwrap();
    assert!(next(&one_in).unwrap().contains("CHAT_LETTER_EXPIRED"));
}

#[test]
fn a_chat_on_the_same_machine_gets_it_directly_and_nobody_writes_to_himself() {
    let d = tempfile::tempdir().unwrap();
    let ((one, _), (two, two_in)) = (chat(d.path(), "id-one", "A1"), chat(d.path(), "id-two", "B2"));
    let server = side(d.path(), Place::Server, vec![one, two]);
    let (code, said) = server.say("id-one", &["send", "Chat B2", "hallo"], 1.0);
    assert!(code == 0 && said.contains("on the server"), "{said}");
    assert!(next(&two_in).unwrap().contains("hallo"));
    assert!(server.say("id-one", &["send", "A1", "hallo"], 1.0).1.starts_with("CHAT_IS_SELF"));
    assert_eq!(server.say("id-one", &["send", "B2", " "], 1.0).0, 1);
    assert_eq!(server.say("id-one", &["send"], 1.0).0, 2);
}

#[test]
fn an_order_nobody_picks_up_is_withdrawn_and_said_to_be_unsent() {
    let dir = tempfile::tempdir().unwrap();
    let post = Post::new(dir.path().into());
    post.touch().unwrap();
    let desk = Desk { post: post.clone(), place: Place::Laptop, here: Vec::new(), me: None, asks_first: false, command: "deck-chat".into(), now: 0.0 };
    let (code, text) = desk.run(&["worker".into(), "list".into()], &mut || Ok(String::new()));
    assert!(code == 1 && text.starts_with("WORKER_NOT_CONNECTED") && text.contains("nothing was sent"), "{text}");
    assert!(post.tasks(f64::MAX).is_empty());
}
