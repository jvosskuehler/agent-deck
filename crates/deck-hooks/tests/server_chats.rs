//! Die Server-Hälfte der Brücke zwischen den Chats: `feed` und `deck-server chat` am echten Programm.
#![cfg(unix)]

mod server_support;

use deck_core::chats::exchange::Mail;
use deck_core::chats::letter::Letter;
use deck_core::chats::post::Outcome;
use deck_core::chats::{Chat, Place};
use deck_core::remote::proto::{ToDeck, ToServer};
use server_support::*;

fn chat(b: &Box_, args: &[&str]) -> (i32, String) {
    let home = b.home().join(".local/share/agent-deck/workers/d1");
    std::fs::create_dir_all(&home).unwrap();
    let mut all = vec!["chat"];
    all.extend(args);
    let o = b.server(&all).env("AGENT_DECK_WORKER_HOME", home).env_remove("CLAUDE_CODE_SESSION_ID").output().unwrap();
    (o.status.code().unwrap(), String::from_utf8_lossy(&o.stdout).into_owned())
}

fn of_laptop() -> Chat {
    Chat { id: "s-laptop".into(), slot: Some("B4".into()), title: "Laptop-Chat".into(), busy: false }
}

#[test]
fn a_chat_on_the_server_reaches_the_laptop_through_the_feed() {
    let b = Box_::new();
    let mut f = Feed::open(&b, start(&b));
    f.until("Liste der Chats", |m| matches!(m, ToDeck::Mail { mail: Mail::Chats { .. } }));
    f.send(ToServer::Mail { mail: Mail::Chats { all: vec![of_laptop()] } });
    wait("Chat des Laptops", || chat(&b, &["list"]).1.contains("B4\tlaptop\tidle\tLaptop-Chat"));

    let said = std::thread::scope(|s| {
        let said = s.spawn(|| chat(&b, &["send", "B4", "hallo"]));
        let ToDeck::Mail { mail: Mail::Letter { letter } } = f.until("Brief", |m| matches!(m, ToDeck::Mail { mail: Mail::Letter { .. } })) else { unreachable!() };
        assert_eq!((letter.to.id.as_str(), letter.text.as_str(), letter.place), ("s-laptop", "hallo", Place::Server));
        f.send(ToServer::Mail { mail: Mail::Done { outcome: Outcome { id: letter.id, problem: String::new() } } });
        said.join().unwrap()
    });
    assert!(said.0 == 0 && said.1.starts_with("Delivered to B4 (Laptop-Chat) on the laptop"), "{said:?}");
}

#[test]
fn a_letter_for_a_chat_that_is_gone_is_answered_with_the_reason() {
    let b = Box_::new();
    let mut f = Feed::open(&b, start(&b));
    let letter = Letter { id: "laptop-1".into(), to: Chat { id: "weg".into(), ..Default::default() }, from: Some(of_laptop()), place: Place::Laptop, bypass: Some(true), text: "x".into(), at: deck_hooks::env::unix_now() };
    f.send(ToServer::Mail { mail: Mail::Letter { letter: Box::new(letter) } });
    let ToDeck::Mail { mail: Mail::Done { outcome } } = f.until("Ergebnis", |m| matches!(m, ToDeck::Mail { mail: Mail::Done { .. } })) else { unreachable!() };
    assert!(outcome.id == "laptop-1" && outcome.problem.starts_with("CHAT_GONE"), "{outcome:?}");
}
