//! Die Server-Seite der Brücke zwischen den Chats (`deck_core::chats`): `deck-server chat`
//! (im Chat `deck-chat`) und das Ende der ständigen Verbindung.

use std::fs;
use std::io;
use std::io::Read;
use std::path::PathBuf;
use std::process::Command;
use std::sync::mpsc::{Receiver, Sender, channel};

use deck_core::chats::command::{Desk, asks_first, own_session};
use deck_core::chats::exchange::{Exchange, Mail};
use deck_core::chats::post::Post;
use deck_core::chats::roster::{Running, running};
use deck_core::chats::{COMMAND, DIR, Place};
use deck_core::chats::task::{Grant, Task};
use deck_core::remote::proto::ToDeck;
use deck_workers::guest;
use deck_workers::places::HOME_ENV;

use super::{Dirs, processes, workers};
use crate::env::unix_now;

pub fn post(dirs: &Dirs, deck: &str) -> Post {
    Post::new(dirs.base().join(DIR).join(deck))
}

fn command_line(pid: u32) -> Option<String> {
    processes::started(pid)?;
    let raw = fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
    Some(String::from_utf8_lossy(&raw).replace('\0', " "))
}

fn here(dirs: &Dirs) -> Vec<Running> {
    let states: Vec<PathBuf> = dirs.names("").iter().map(|n| dirs.state(n)).collect();
    running(&dirs.home.join(".claude"), &states, &command_line)
}

/// Das Ende der Brücke, solange die Verbindung steht.
pub struct End {
    exchange: Exchange,
    deck: String,
    /// Der Laptop richtet den Server ein und darf hier alles, was ein Chat hier darf.
    grant: Grant,
    done: (Sender<Mail>, Receiver<Mail>),
    /// Schon gemeldet; ein voller Datenträger soll nicht jede Sekunde im Protokoll stehen.
    failed: bool,
}

impl End {
    pub fn new(dirs: &Dirs, deck: &str, repos_root: &str) -> End {
        let grant = Grant { from: Place::Laptop, repos_root: repos_root.into() };
        End { exchange: Exchange::new(post(dirs, deck), Place::Server, None), deck: deck.into(), grant, done: channel(), failed: false }
    }

    /// Daneben, damit die Verbindung nicht darauf wartet.
    fn execute(&self, dirs: &Dirs, task: Task) {
        let (dirs, deck, grant, tx) = (dirs.clone(), self.deck.clone(), self.grant.clone(), self.done.0.clone());
        std::thread::spawn(move || {
            let scratch = dirs.base().join(DIR).join(&deck).join("run");
            let report = guest::execute(&task, Some(&grant), &scratch, &|| deck_worker(&dirs, &deck));
            let _ = tx.send(Mail::Report { report });
        });
    }

    pub fn tick(&mut self, dirs: &Dirs) -> Vec<ToDeck> {
        let r = self.exchange.tick(&here(dirs), unix_now());
        let mut out = self.told(r);
        out.extend(self.done.1.try_iter().map(|mail| ToDeck::Mail { mail }));
        out
    }

    pub fn take(&mut self, dirs: &Dirs, mail: Mail) -> Vec<ToDeck> {
        if let Mail::Task { task } = mail {
            self.execute(dirs, *task);
            return Vec::new();
        }
        let r = self.exchange.take(mail, &here(dirs));
        self.told(r)
    }

    fn told(&mut self, r: io::Result<Vec<Mail>>) -> Vec<ToDeck> {
        let first = r.is_err() && !self.failed;
        self.failed = r.is_err();
        match r {
            Ok(all) => all.into_iter().map(|mail| ToDeck::Mail { mail }).collect(),
            Err(e) if first => vec![ToDeck::Note { text: format!("CHAT_POST_FAILED: {:?}", e.kind()) }],
            Err(_) => Vec::new(),
        }
    }
}

/// In einer Anmeldeshell wie jeder Chat hier: sonst fehlte dem Arbeiter der halbe PATH.
fn deck_worker(dirs: &Dirs, deck: &str) -> Command {
    const SCRIPT: &str = concat!(deck_core::find_claude!(), r#"echo "=deck-worker="; echo "=deck-worker=" >&2; exec "$0" worker "$@""#);
    let mut c = Command::new("bash");
    c.args(["-lic", SCRIPT]).arg(std::env::current_exe().unwrap_or_else(|_| COMMAND.into())).current_dir(&dirs.home).env(HOME_ENV, workers::root(dirs, deck));
    c
}

pub fn main(dirs: &Dirs, args: &[String]) -> i32 {
    let Some(deck) = workers::deck(dirs) else {
        eprintln!("{COMMAND} only works in a chat of the Agent Deck.");
        return 1;
    };
    let desk = Desk {
        post: post(dirs, &deck),
        place: Place::Server,
        here: here(dirs),
        me: own_session(),
        asks_first: asks_first(&dirs.home.join(".claude")),
        command: COMMAND.into(),
        now: unix_now(),
    };
    let (code, text) = desk.run(args, &mut || {
        let mut s = String::new();
        io::stdin().read_to_string(&mut s).map(|_| s)
    });
    println!("{text}");
    code
}
