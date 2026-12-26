//! `deck-laptop` im Chat auf dem Server (`deck-server laptop`): Arbeit vom Laptop herholen
//! und Ports dorthin durchreichen (`deck_core::remote::sync::ask`).
//!
//! Eine Frage ist eine Datei unter `asks/<Kennung>`; die Verbindung reicht sie weiter, das
//! Deck antwortet mit `deck-server bring`. Ausgaben sind englisch: sie liest Claude.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use deck_core::orphans::MARKER_VAR;
use deck_core::paths::{load_json, save_json};
use deck_core::remote::moving::pack_name;
use deck_core::remote::slots::valid_name;
use deck_core::remote::sync::PUT;
use deck_core::remote::sync::ask::{Answer, Ask, Bring, COMMAND, Port, Want, inside, valid_id};
use serde_json::{Map, Value};

use super::{Dirs, moving, sync, workers};
use crate::env::unix_now;

const UP: &str = "up";
const PORTS: &str = "ports.json";
const SEEN: &str = "seen.json";
/// So alt darf das Lebenszeichen der Verbindung sein.
const QUIET: Duration = Duration::from_secs(90);
const LONGEST: Duration = Duration::from_secs(1800);
const AWAY: &str = "The laptop is not connected right now. Work with what is on the server and origin, or ask the user to open the laptop.";

fn dir(dirs: &Dirs, deck: &str) -> PathBuf {
    dirs.base().join("asks").join(deck)
}

fn age(p: &Path) -> Option<Duration> {
    SystemTime::now().duration_since(fs::metadata(p).ok()?.modified().ok()?).ok()
}

/// Die Verbindung zum Laptop steht.
pub fn touch(dirs: &Dirs, deck: &str) {
    let d = dir(dirs, deck);
    let _ = fs::create_dir_all(&d).and_then(|()| fs::write(d.join(UP), ""));
}

pub fn gone(dirs: &Dirs, deck: &str) {
    let _ = fs::remove_file(dir(dirs, deck).join(UP));
}

/// Fragen ohne Antwort. Was niemand mehr erwartet, geht weg.
pub fn open(dirs: &Dirs, deck: &str) -> Vec<Ask> {
    let mut out = Vec::new();
    for e in fs::read_dir(dir(dirs, deck)).into_iter().flatten().flatten() {
        let (path, name) = (e.path(), e.file_name().to_string_lossy().into_owned());
        let answered = name.ends_with(".answer");
        if !answered && !name.ends_with(".ask") {
            continue;
        }
        if age(&path).is_some_and(|a| a > LONGEST) {
            let _ = fs::remove_file(&path);
        } else if !answered {
            out.extend(load_json(&path).and_then(|v| serde_json::from_value::<Ask>(v).ok()).filter(|a| valid_id(&a.id)));
        }
    }
    out
}

fn question(dirs: &Dirs, deck: &str, want: Want) -> Result<Answer, String> {
    let d = dir(dirs, deck);
    let away = || age(&d.join(UP)).is_none_or(|a| a > QUIET);
    if away() {
        return Err(AWAY.into());
    }
    let id = format!("{}-{:x}", std::process::id(), (unix_now() * 1000.0) as u64);
    let (ask, reply) = (d.join(format!("{id}.ask")), d.join(format!("{id}.answer")));
    let v = serde_json::to_value(Ask { id, want }).map_err(|e| e.to_string())?;
    save_json(&ask, &v).map_err(|e| e.to_string())?;
    let until = Instant::now() + LONGEST;
    let out = loop {
        if let Some(a) = load_json(&reply).and_then(|v| serde_json::from_value::<Answer>(v).ok()) {
            break if a.problem.is_empty() { Ok(a) } else { Err(a.problem) };
        }
        if away() || Instant::now() > until {
            break Err(AWAY.into());
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    let _ = fs::remove_file(ask);
    let _ = fs::remove_file(reply);
    out
}

/// `deck-server bring`: die Antwort des Laptops einsortieren.
pub fn bring(dirs: &Dirs, deck: &str) -> i32 {
    if !valid_name(deck) {
        return 2;
    }
    let done = sync::unpacked(dirs, |from| {
        let b: Bring = load_json(&from.join(PUT)).and_then(|v| serde_json::from_value(v).ok()).filter(|b: &Bring| valid_id(&b.id)).ok_or("REMOTE_SYNC_UNREADABLE")?;
        let mut a = Answer { list: b.list, problem: b.problem, placed: None };
        if let Some(c) = &b.checkout {
            let file = sync::root(dirs).join(SEEN);
            let seen = match load_json(&file) {
                Some(Value::Object(m)) => m,
                _ => Map::new(),
            };
            match moving::place(dirs, &b.repos_root, seen, c, &from.join(pack_name(0))) {
                Ok((placed, seen)) => {
                    a.placed = Some(placed);
                    save_json(&file, &Value::Object(seen)).map_err(|e| e.to_string())?;
                }
                Err(e) => a.problem = e,
            }
        }
        let v = serde_json::to_value(&a).map_err(|e| e.to_string())?;
        save_json(&dir(dirs, deck).join(format!("{}.answer", b.id)), &v).map_err(|e| e.to_string())
    });
    match done {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("Agent Deck: {e}");
            1
        }
    }
}

/// Von Hand freigegebene Ports der Sitzungen, die es noch gibt.
pub fn named_ports(dirs: &Dirs, deck: &str, sessions: &[String]) -> Vec<Port> {
    let all: Vec<Port> = load_json(&dir(dirs, deck).join(PORTS)).and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
    all.into_iter().filter(|p| sessions.contains(&p.session)).collect()
}

fn name_port(dirs: &Dirs, deck: &str, port: u16) -> std::io::Result<()> {
    let session = std::env::var(MARKER_VAR).unwrap_or_default();
    let file = dir(dirs, deck).join(PORTS);
    let mut all: Vec<Port> = load_json(&file).and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
    all.retain(|p| p.port != port && dirs.session(&p.session).exists());
    all.push(Port { port, session });
    save_json(&file, &serde_json::to_value(all).unwrap_or_default())
}

fn report(r: Result<Answer, String>) -> i32 {
    let a = match r {
        Ok(a) => a,
        Err(e) => {
            println!("{e}");
            return 1;
        }
    };
    for l in &a.list {
        println!("{}\t{}", l.path, if l.branch.is_empty() { "(no branch)" } else { &l.branch });
    }
    if let Some(p) = a.placed {
        let branch = if p.branch.is_empty() { "without a branch".into() } else { format!("on branch {}", p.branch) };
        println!("{} is here: {} {branch}{}.", p.from, p.to, if p.dirty { ", with its uncommitted changes" } else { "" });
        println!("Not copied: ignored files such as .env and node_modules.");
        if !p.problem.is_empty() {
            println!("Note: {}.", p.problem);
        }
    }
    0
}

pub fn main(dirs: &Dirs, args: &[String]) -> i32 {
    let Some(deck) = workers::deck(dirs) else {
        eprintln!("{COMMAND} only works in a chat of the Agent Deck.");
        return 1;
    };
    let word = |i: usize| args.get(i).map_or("", String::as_str);
    match (word(0), word(1)) {
        ("list", "") => report(question(dirs, &deck, Want::List)),
        ("checkout", p) if inside(p).is_some() => report(question(dirs, &deck, Want::Checkout { path: inside(p).unwrap_or_default() })),
        ("port", p) if p.parse::<u16>().is_ok_and(|p| p > 0) => match name_port(dirs, &deck, p.parse().unwrap_or_default()) {
            Ok(()) => {
                println!("http://localhost:{p} on the laptop now leads here, as long as this chat is open and the port is free there.");
                0
            }
            Err(e) => {
                eprintln!("{e}");
                1
            }
        },
        _ => {
            eprintln!("{COMMAND} list                 every checkout on the laptop, below its repos folder\n{COMMAND} checkout <path>      bring one here, e.g. wt/4500-api, with branch and uncommitted changes\n{COMMAND} port <port>          open a port of this server (a container) on the laptop");
            2
        }
    }
}
