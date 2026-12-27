//! Die Server-Hälfte der Brücke zwischen den Chats: `feed` und `deck-server chat` am echten Programm.
#![cfg(unix)]

mod server_support;

use deck_core::chats::exchange::Mail;
use deck_core::chats::letter::Letter;
use deck_core::chats::post::Outcome;
use deck_core::chats::task::{Do, Report, Task};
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

fn order(f: &mut Feed, id: &str, what: Do) -> Report {
    let task = Task { id: id.into(), name: "bau".into(), what, from: Some(of_laptop()), shell: None, bypass: Some(true), at: deck_hooks::env::unix_now() };
    f.send(ToServer::Mail { mail: Mail::Task { task: Box::new(task) } });
    let ToDeck::Mail { mail: Mail::Report { report } } = f.until(id, |m| matches!(m, ToDeck::Mail { mail: Mail::Report { report } } if report.id == id)) else { unreachable!() };
    report
}

#[test]
fn a_chat_on_the_laptop_starts_a_worker_here_and_gets_its_result() {
    let b = Box_::new();
    b.play(r#"#!/bin/bash
if [ "$1" = auth ]; then echo '{"loggedIn": true}'; exit 0; fi
echo '{"type":"system","subtype":"init","session_id":"00000000-0000-4000-8000-000000000009"}'
read -r line; echo "$PWD $line" > "$HOME/order.txt"
echo '{"type":"result","subtype":"success","is_error":false,"result":"alles gebaut","session_id":"00000000-0000-4000-8000-000000000009"}'
cat > /dev/null
"#);
    let mut f = Feed::open(&b, start(&b));
    f.send(ToServer::Accounts { accounts: vec![deck_core::remote::accounts::ServerAccount { id: "main".into(), only: true, ..Default::default() }] });
    std::fs::write(b.home().join(".claude/.credentials.json"), "{}").or_else(|_| std::fs::create_dir_all(b.home().join(".claude")).and_then(|()| std::fs::write(b.home().join(".claude/.credentials.json"), "{}"))).unwrap();
    assert!(order(&mut f, "t-0", Do::Start { cwd: "../..".into(), prompt: "x".into(), model: None, effort: None }).text.starts_with("WORKER_FOLDER_REFUSED"));
    let r = order(&mut f, "t-1", Do::Start { cwd: "api".into(), prompt: "bau es".into(), model: None, effort: None });
    assert_eq!((r.code, r.text.as_str()), (0, "Started bau."));
    let mut n = 1;
    let last = loop {
        n += 1;
        let r = order(&mut f, &format!("t-{n}"), Do::Result);
        if r.code != 124 || n > 40 {
            break r;
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    };
    assert_eq!((last.code, last.text.trim()), (0, "alles gebaut"));
    let got = std::fs::read_to_string(b.home().join("order.txt")).unwrap();
    assert!(got.contains("/repos/api ") && got.contains("chat B4 (Laptop-Chat) on the laptop") && got.contains("bau es"), "{got}");
    assert!(order(&mut f, "t-99", Do::List).text.starts_with("bau\tdone\t"));
}

#[test]
fn an_order_to_the_laptop_needs_the_connection_and_brings_its_answer_back() {
    let b = Box_::new();
    let (code, text) = chat(&b, &["worker", "list"]);
    assert!(code == 1 && text.starts_with("WORKER_NOT_CONNECTED"), "{text}");
    let mut f = Feed::open(&b, start(&b));
    f.until("Liste der Chats", |m| matches!(m, ToDeck::Mail { mail: Mail::Chats { .. } }));
    let said = std::thread::scope(|s| {
        let said = s.spawn(|| chat(&b, &["worker", "start", "bau", "--cwd", "wt/a", "--prompt", "los", "--model", "sonnet"]));
        let ToDeck::Mail { mail: Mail::Task { task } } = f.until("Auftrag", |m| matches!(m, ToDeck::Mail { mail: Mail::Task { .. } })) else { unreachable!() };
        assert_eq!(task.what, Do::Start { cwd: "wt/a".into(), prompt: "los".into(), model: Some("sonnet".into()), effort: None });
        f.send(ToServer::Mail { mail: Mail::Report { report: Report { id: task.id, code: 1, text: "WORKERS_NO_FOLDER".into() } } });
        said.join().unwrap()
    });
    assert_eq!((said.0, said.1.trim()), (1, "WORKERS_NO_FOLDER"));
    let (code, text) = chat(&b, &["worker", "start", "bau", "--cwd", "a", "--prompt", "x", "--permission-mode", "bypassPermissions"]);
    assert!(code == 2 && text.contains("up to the other machine"), "{text}");
}
