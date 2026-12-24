//! `deck-server feed`: die ständige Verbindung zum Deck (`deck_core::remote::proto`).
//! Endet, sobald stdin zu ist oder stdout nichts mehr annimmt.

use std::io::{BufRead, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use deck_core::remote::probe::{Login, parse_login};
use deck_core::remote::proto::{PING_S, ToDeck, ToServer, VERSION, decode, encode};
use deck_core::remote::slots::valid_name;

use super::tmux::Tmux;
use super::watch::Watch;
use super::{Dirs, boot};
use crate::env::unix_now;

const TICK: Duration = Duration::from_millis(250);
const LIVE_EVERY: Duration = Duration::from_secs(2);
const HEADS_EVERY: Duration = Duration::from_secs(4);
const REPOS_EVERY: Duration = Duration::from_secs(30);
const LOGIN_EVERY: Duration = Duration::from_secs(1800);

enum Event {
    Command(ToServer),
    Login(Login),
    Closed,
}

fn check_login(tx: &Sender<Event>) {
    let tx = tx.clone();
    std::thread::spawn(move || {
        let out = Command::new("bash")
            .args(["-lic", "claude auth status --json || claude auth status"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output();
        let text = out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
        let _ = tx.send(Event::Login(parse_login(&text, unix_now())));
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
}

fn send(out: &mut impl Write, all: &[ToDeck]) -> std::io::Result<()> {
    for m in all {
        out.write_all(encode(m).as_bytes())?;
    }
    if all.is_empty() { Ok(()) } else { out.flush() }
}

fn serve(dirs: &Dirs, tmux: &Tmux, w: &mut Watch, rx: &Receiver<Event>, tx: &Sender<Event>, out: &mut impl Write) -> std::io::Result<()> {
    let (mut live_due, mut heads_due, mut repos_due) = (Due(None, LIVE_EVERY), Due(None, HEADS_EVERY), Due(None, REPOS_EVERY));
    let (mut login_due, mut ping_due) = (Due(None, LOGIN_EVERY), Due(Some(Instant::now()), Duration::from_secs(PING_S)));
    let mut last_live = None;
    let mut settled = false;
    loop {
        send(out, &w.states(dirs))?;
        let (logs, more) = w.logs();
        send(out, &logs)?;
        if live_due.now() {
            let live = w.live(&tmux.list());
            if last_live.as_ref() != Some(&live) {
                send(out, &[ToDeck::Live { sessions: live.clone() }])?;
                last_live = Some(live);
            }
        }
        if heads_due.now() {
            send(out, &w.heads())?;
        }
        if repos_due.now() {
            send(out, w.repos().as_slice())?;
        }
        if login_due.now() {
            check_login(tx);
        }
        if ping_due.now() {
            send(out, &[ToDeck::Ping])?;
        }
        // Erst nach dem ersten Durchgang: das Deck soll darauf nicht warten.
        if !std::mem::replace(&mut settled, true) {
            boot::install(dirs);
            boot::prune(dirs, tmux);
        }
        let event = match rx.recv_timeout(if more { Duration::ZERO } else { TICK }) {
            Ok(e) => e,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
        };
        match event {
            Event::Closed => return Ok(()),
            Event::Login(l) => send(out, &[ToDeck::Login { ok: l.ok, until: l.until }])?,
            Event::Command(ToServer::Kill { name }) if valid_name(&name) => {
                tmux.kill(&name);
                send(out, &w.logs().0)?;
                let _ = std::fs::remove_dir_all(dirs.session(&name));
                w.resend(&name);
                last_live = None;
                send(out, &[ToDeck::Killed { name }])?;
            }
            Event::Command(ToServer::Resend { name }) => w.resend(&name),
            Event::Command(ToServer::CheckLogin) => check_login(tx),
            Event::Command(_) => {}
        }
    }
}
