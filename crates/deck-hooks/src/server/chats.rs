//! Die Server-Seite der Brücke zwischen den Chats (`deck_core::chats`): `deck-server chat`
//! (im Chat `deck-chat`) und das Ende der ständigen Verbindung.

use std::fs;
use std::io;
use std::io::Read;
use std::path::PathBuf;

use deck_core::chats::command::{Desk, asks_first, own_session};
use deck_core::chats::exchange::{Exchange, Mail};
use deck_core::chats::post::Post;
use deck_core::chats::roster::{Running, running};
use deck_core::chats::{COMMAND, DIR, Place};
use deck_core::remote::proto::ToDeck;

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
    /// Schon gemeldet; ein voller Datenträger soll nicht jede Sekunde im Protokoll stehen.
    failed: bool,
}

impl End {
    pub fn new(dirs: &Dirs, deck: &str) -> End {
        End { exchange: Exchange::new(post(dirs, deck), Place::Server, None), failed: false }
    }

    pub fn tick(&mut self, dirs: &Dirs) -> Vec<ToDeck> {
        let r = self.exchange.tick(&here(dirs), unix_now());
        self.told(r)
    }

    pub fn take(&mut self, dirs: &Dirs, mail: Mail) -> Vec<ToDeck> {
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
