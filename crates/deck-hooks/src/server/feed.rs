//! `deck-server feed`: die ständige Verbindung zum Deck (`deck_core::remote::proto`).
//! Endet, sobald stdin zu ist oder stdout nichts mehr annimmt.

use std::io::{BufRead, Write};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use deck_core::remote::accounts::{AccountLogin, ServerAccount};
use deck_core::remote::proto::{PING_S, ToDeck, ToServer, VERSION, decode, encode};
use deck_core::remote::slots::valid_name;

use super::tmux::Tmux;
use super::watch::Watch;
use super::{Dirs, accounts, boot};
use crate::env::unix_now;

const TICK: Duration = Duration::from_millis(250);
const LIVE_EVERY: Duration = Duration::from_secs(2);
const HEADS_EVERY: Duration = Duration::from_secs(4);
const REPOS_EVERY: Duration = Duration::from_secs(30);
const LOGIN_EVERY: Duration = Duration::from_secs(1800);

enum Event {
    Command(ToServer),
    /// Mit der Nummer der Liste, nach der gefragt wurde.
    Logins(u64, Vec<AccountLogin>),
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
    let mut stamp = accounts::login_stamp(dirs);
    let mut last_live = None;
    let (mut settled, mut list_number) = (false, 0);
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
            Event::Logins(n, accounts) if n == list_number => send(out, &[ToDeck::Logins { accounts }])?,
            Event::Logins(..) => {}
            Event::Command(ToServer::Kill { name }) if valid_name(&name) => {
                tmux.kill(&name);
                send(out, &w.logs().0)?;
                let _ = std::fs::remove_dir_all(dirs.session(&name));
                w.resend(&name);
                last_live = None;
                send(out, &[ToDeck::Killed { name }])?;
            }
            Event::Command(ToServer::Resend { name }) => w.resend(&name),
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
