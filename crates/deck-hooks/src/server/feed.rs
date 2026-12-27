//! `deck-server feed`: die ständige Verbindung zum Deck (`deck_core::remote::proto`).
//! Endet, sobald stdin zu ist oder stdout nichts mehr annimmt.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use deck_core::claude::summary_cache::{merge_cache, summary_dir};
use deck_core::remote::accounts::{AccountLogin, ServerAccount};
use deck_core::remote::proto::{CostPiece, PING_S, SessionTitle, ToDeck, ToServer, VERSION, decode, encode};
use deck_core::remote::slots::{server_slot, valid_name};
use deck_core::paths::save_json;
use deck_core::tile_refs::refs_path;
use serde_json::Value;

use super::tmux::Tmux;
use super::watch::Watch;
use super::{Dirs, accounts, boot, chats, costs, laptop, outbox, ports, sync, workers};
use crate::env::unix_now;

const TICK: Duration = Duration::from_millis(250);
const LIVE_EVERY: Duration = Duration::from_secs(2);
const HEADS_EVERY: Duration = Duration::from_secs(4);
const REPOS_EVERY: Duration = Duration::from_secs(30);
const LOGIN_EVERY: Duration = Duration::from_secs(1800);
const ASKS_EVERY: Duration = Duration::from_secs(1);
const CHATS_EVERY: Duration = Duration::from_secs(1);
const PORTS_EVERY: Duration = Duration::from_secs(5);
const MEMORIES_EVERY: Duration = Duration::from_secs(20);
const OUT_EVERY: Duration = Duration::from_secs(120);

enum Event {
    Command(ToServer),
    /// Mit der Nummer der Liste, nach der gefragt wurde.
    Logins(u64, Vec<AccountLogin>),
    Out(BTreeMap<String, String>),
    Costs(Vec<CostPiece>),
    Closed,
}

fn check_logins(dirs: &Dirs, number: u64, list: &[ServerAccount], tx: &Sender<Event>) {
    let (dirs, list, tx) = (dirs.clone(), list.to_vec(), tx.clone());
    std::thread::spawn(move || {
        let _ = tx.send(Event::Logins(number, accounts::logins(&dirs, &list, unix_now())));
    });
}

fn read_commands(input: impl BufRead + Send + 'static, tx: Sender<Event>) {
    std::thread::spawn(move || {
        for line in input.lines().map_while(Result::ok) {
            if let Some(c) = decode::<ToServer>(&line)
                && tx.send(Event::Command(c)).is_err()
            {
                return;
            }
        }
        let _ = tx.send(Event::Closed);
    });
}

/// Etwas, das höchstens alle `every` fällig ist, das erste Mal sofort.
struct Due(Option<Instant>, Duration);

impl Due {
    fn now(&mut self) -> bool {
        let due = self.0.is_none_or(|t| t.elapsed() >= self.1);
        if due {
            self.0 = Some(Instant::now());
        }
        due
    }
}

/// Was nur mit eingeschaltetem Abgleich gemeldet wird.
struct Synced {
    asks: Due,
    ports: Due,
    memories: Due,
    out: Due,
    /// Läuft die Suche nach Arbeit für den Laptop gerade?
    looking: bool,
    asked: BTreeSet<String>,
    last: [Option<ToDeck>; 3],
}

impl Synced {
    fn new() -> Synced {
        let due = |every| Due(None, every);
        Synced { asks: due(ASKS_EVERY), ports: due(PORTS_EVERY), memories: due(MEMORIES_EVERY), out: due(OUT_EVERY), looking: false, asked: BTreeSet::new(), last: [None, None, None] }
    }

    /// `m`, wenn es sich gegenüber dem letzten Mal geändert hat.
    fn news(&mut self, i: usize, m: ToDeck) -> Option<ToDeck> {
        (self.last[i].as_ref() != Some(&m)).then(|| {
            self.last[i] = Some(m.clone());
            m
        })
    }

    fn tick(&mut self, dirs: &Dirs, tmux: &Tmux, w: &Watch, tx: &Sender<Event>) -> Vec<ToDeck> {
        let mut out = Vec::new();
        if self.asks.now() {
            laptop::touch(dirs, &w.deck);
            let open = laptop::open(dirs, &w.deck);
            out.extend(open.into_iter().filter(|a| self.asked.insert(a.id.clone())).map(|ask| ToDeck::Ask { ask }));
        }
        if self.ports.now() {
            let prefix = format!("{}-", w.deck);
            let sessions: Vec<String> = tmux.list().into_iter().filter(|n| n.starts_with(&prefix)).collect();
            out.extend(self.news(0, ToDeck::Ports { all: ports::ports(dirs, tmux, &w.deck, &sessions) }));
        }
        if self.memories.now() {
            out.extend(self.news(1, ToDeck::Memories { stamp: sync::memory_stamp(dirs) }));
        }
        if !self.looking && self.out.now() {
            self.looking = true;
            let (root, since, tx) = (PathBuf::from(&w.repos_root), sync::since(dirs), tx.clone());
            std::thread::spawn(move || tx.send(Event::Out(outbox::collect(&root, since))));
        }
        out
    }
}

pub fn feed(dirs: &Dirs, input: impl BufRead + Send + 'static, out: &mut impl Write) {
    let (tx, rx) = channel();
    read_commands(input, tx.clone());
    // Ohne Startangaben kein Lauf: dann ist am anderen Ende kein Deck.
    let Ok(Event::Command(ToServer::Start { deck, repos_root, files, logs })) = rx.recv_timeout(Duration::from_secs(30)) else { return };
    if !valid_name(&deck) {
        return;
    }
    let mut w = Watch::new(deck, repos_root, files, logs);
    if send(out, &[ToDeck::Hello { v: VERSION, now: unix_now() }]).is_err() {
        return;
    }
    let tmux = Tmux::new(dirs);
    let _ = serve(dirs, &tmux, &mut w, &rx, &tx, out);
    laptop::gone(dirs, &w.deck);
    chats::post(dirs, &w.deck).down();
}

fn send(out: &mut impl Write, all: &[ToDeck]) -> std::io::Result<()> {
    for m in all {
        out.write_all(encode(m).as_bytes())?;
    }
    if all.is_empty() { Ok(()) } else { out.flush() }
}

fn failed_note(code: &str, r: std::io::Result<()>) -> Vec<ToDeck> {
    r.err().map(|e| ToDeck::Note { text: format!("{code}: {:?}", e.kind()) }).into_iter().collect()
}

/// Dorthin legen, wo die Statuszeile der Sitzung den Titel sucht wie auf dem Laptop.
fn take_titles(dirs: &Dirs, deck: &str, titles: &BTreeMap<String, SessionTitle>) -> std::io::Result<()> {
    for name in dirs.names(deck) {
        if let Some(t) = titles.get(&name) {
            merge_cache(&summary_dir(&dirs.state(&name)), &t.session_id, vec![("title", t.title.clone().into())])?;
        }
    }
    Ok(())
}

fn take_tiles(dirs: &Dirs, deck: &str, tiles: &BTreeMap<String, Value>) -> std::io::Result<()> {
    for name in dirs.names(deck) {
        if let Some(t) = tiles.get(&name) {
            save_json(&refs_path(&dirs.state(&name), server_slot(&name)), t)?;
        }
    }
    Ok(())
}

fn serve(dirs: &Dirs, tmux: &Tmux, w: &mut Watch, rx: &Receiver<Event>, tx: &Sender<Event>, out: &mut impl Write) -> std::io::Result<()> {
    let (mut live_due, mut heads_due, mut repos_due) = (Due(None, LIVE_EVERY), Due(None, HEADS_EVERY), Due(None, REPOS_EVERY));
    let (mut login_due, mut ping_due) = (Due(None, LOGIN_EVERY), Due(Some(Instant::now()), Duration::from_secs(PING_S)));
    let mut stamp = accounts::login_stamp(dirs);
    let mut last_live = None;
    let (mut watch, mut last_workers) = (workers::watch(dirs, &w.deck), Vec::new());
    let (mut settled, mut list_number) = (false, 0);
    let mut synced: Option<Synced> = None;
    let (mut chats_due, mut chats) = (Due(None, CHATS_EVERY), chats::End::new(dirs, &w.deck, &w.repos_root));
    loop {
        send(out, &w.states(dirs))?;
        let (logs, more) = w.logs();
        send(out, &logs)?;
        if live_due.now() {
            let live = w.live(dirs, &tmux.list());
            if last_live.as_ref() != Some(&live) {
                send(out, &[ToDeck::Live { sessions: live.clone() }])?;
                last_live = Some(live);
            }
            let now = workers::shown(&mut watch, unix_now());
            if last_workers != now {
                send(out, &[ToDeck::Workers { all: now.clone() }])?;
                last_workers = now;
            }
        }
        if heads_due.now() {
            send(out, &w.heads())?;
            send(out, &w.usage(dirs))?;
            // Eine Anmeldung im Terminal des Servers oder über einen anderen Laptop.
            if std::mem::replace(&mut stamp, accounts::login_stamp(dirs)) != stamp {
                login_due.0 = None;
            }
        }
        if repos_due.now() {
            send(out, w.repos().as_slice())?;
        }
        if !w.accounts.is_empty() && login_due.now() {
            check_logins(dirs, list_number, &w.accounts, tx);
        }
        if let Some(s) = &mut synced {
            send(out, &s.tick(dirs, tmux, w, tx))?;
        }
        if chats_due.now() {
            send(out, &chats.tick(dirs))?;
        }
        if ping_due.now() {
            send(out, &[ToDeck::Ping])?;
        }
        // Erst nach dem ersten Durchgang: das Deck soll darauf nicht warten.
        if !std::mem::replace(&mut settled, true) {
            if let Err(step) = boot::install(dirs) {
                send(out, &[ToDeck::Note { text: format!("REMOTE_BOOT_SERVICE_FAILED: {step}") }])?;
            }
            boot::prune(dirs, tmux);
            // Ohne systemd hat das nach einem Neustart noch niemand getan.
            let dirs = dirs.clone();
            std::thread::spawn(move || workers::resume_lost(&dirs));
        }
        let event = match rx.recv_timeout(if more { Duration::ZERO } else { TICK }) {
            Ok(e) => e,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
        };
        match event {
            Event::Closed => return Ok(()),
            Event::Logins(n, accounts) if n == list_number => {
                let saved = workers::note_logins(dirs, &w.deck, &accounts);
                send(out, &[ToDeck::Logins { accounts }])?;
                send(out, &failed_note("WORKER_LOGINS_UNSAVED", saved))?;
            }
            Event::Logins(..) => {}
            Event::Out(repos) => {
                if let Some(s) = &mut synced {
                    s.looking = false;
                    send(out, s.news(2, ToDeck::Out { repos }).as_slice())?;
                }
            }
            Event::Costs(pieces) => send(out, &[ToDeck::Costs { pieces }])?,
            Event::Command(ToServer::Costs { seen }) => {
                let tx = tx.clone();
                costs::watch(dirs.home.join(".claude/projects"), seen, move |p| tx.send(Event::Costs(p)).is_ok());
            }
            Event::Command(ToServer::Sync { on }) => {
                synced = on.then(Synced::new);
                if !on {
                    laptop::gone(dirs, &w.deck);
                }
            }
            Event::Command(ToServer::Kill { name }) if valid_name(&name) => {
                tmux.kill(&name);
                send(out, &w.logs().0)?;
                let _ = std::fs::remove_dir_all(dirs.session(&name));
                w.resend(&name);
                last_live = None;
                send(out, &[ToDeck::Killed { name }])?;
            }
            Event::Command(ToServer::Resend { name }) => w.resend(&name),
            Event::Command(ToServer::Budget { usage, live, limits }) => {
                send(out, &failed_note("WORKER_BUDGET_UNSAVED", workers::take_budget(dirs, &w.deck, usage, live, &limits)))?;
            }
            Event::Command(ToServer::Titles { titles }) => send(out, &failed_note("REMOTE_TITLES_UNSAVED", take_titles(dirs, &w.deck, &titles)))?,
            Event::Command(ToServer::Tiles { tiles }) => send(out, &failed_note("REMOTE_TILES_UNSAVED", take_tiles(dirs, &w.deck, &tiles)))?,
            Event::Command(ToServer::Mail { mail }) => send(out, &chats.take(dirs, mail))?,
            Event::Command(ToServer::CheckLogin) => login_due.0 = None,
            Event::Command(ToServer::Accounts { accounts }) => {
                let (list, failed) = accounts::apply(dirs, &w.deck, accounts);
                w.accounts = list;
                list_number += 1;
                send(out, &failed.into_iter().map(|text| ToDeck::Note { text }).collect::<Vec<_>>())?;
                (login_due.0, last_live) = (None, None);
            }
            Event::Command(_) => {}
        }
    }
}
