//! Ein gespielter Server mit mehreren Konten für die Tests: meldet, wer dort angemeldet ist
//! und unter wem seine Sitzungen laufen.

use std::fs;
use std::io::{Read, Write};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use deck_core::account_settle::SETTLE_S;
use deck_core::accounts::MAIN;
use deck_core::remote::accounts::{AccountLogin, LoginState};
use deck_core::remote::host::Host;
use deck_core::remote::moving::{ANSWER, Landed};
use deck_core::remote::launch::{ServerSpec, WindowSpec, decode};
use deck_core::remote::proto::{Live, ToDeck, encode};
use deck_core::remote::{DECK_ID, MODE, SERVERS};
use deck_services::remote::bundle::PROGRAMS;
use deck_services::remote::hub::{Hub, LinkState};
use deck_services::remote::ssh::{Link, Output, Ssh};
use serde_json::json;

use crate::tests::Rig;
use crate::tests_accounts::{agent, launches, shell_at, three_accounts};

pub(crate) const T0: f64 = 5_000.0;
pub(crate) const SID: &str = "f9cc922b-c282-46f1-afa7-97d71d17b0b9";
pub(crate) const ALL: [LoginState; 3] = [LoginState::SignedIn; 3];

#[derive(Default)]
struct Server {
    /// Antwort auf `deck-server receive`; ohne sie scheitert es.
    landed: Mutex<Option<Landed>>,
    received: Mutex<Vec<Vec<u8>>>,
    say: Mutex<Option<Sender<Vec<u8>>>>,
}

struct Pipe(Receiver<Vec<u8>>, Vec<u8>);

impl Read for Pipe {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.1.is_empty() {
            self.1 = self.0.recv().unwrap_or_default();
        }
        let n = self.1.len().min(buf.len());
        buf[..n].copy_from_slice(&self.1[..n]);
        self.1.drain(..n);
        Ok(n)
    }
}

struct Ignored;

impl Write for Ignored {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Ssh for Server {
    fn run(&self, _: &Host, cmd: &str, input: &[u8], _: Duration) -> Result<Output, String> {
        let mut out = Output::default();
        if cmd.contains("receive") {
            self.received.lock().unwrap().push(input.to_vec());
            if let Some(l) = &*self.landed.lock().unwrap() {
                out.stdout = format!("hallo\n{ANSWER}{}\n", serde_json::to_string(l).unwrap());
            }
        }
        Ok(out)
    }
    fn open(&self, _: &Host, _: &str) -> Result<Link, String> {
        let (say, out) = channel();
        let ends = say.clone();
        *self.say.lock().unwrap() = Some(say);
        Ok(Link {
            input: Box::new(Ignored),
            output: Box::new(Pipe(out, vec![])),
            finish: Box::new(|| (255, String::new())),
            abort: Box::new(move || {
                let _ = ends.send(vec![]);
            }),
        })
    }
}

pub(crate) struct World {
    pub(crate) r: Rig,
    server: Arc<Server>,
    pub(crate) hub: Hub,
}

impl Drop for World {
    fn drop(&mut self) {
        self.hub.stop();
    }
}

pub(crate) fn until(what: &str, mut f: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    while !f() {
        assert!(Instant::now() < end, "{what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

impl World {
    /// Drei Konten hier, `logins` ist ihr Stand auf dem Server, der Remote-Modus ist an.
    pub(crate) fn new(logins: [LoginState; 3]) -> World {
        let mut r = three_accounts();
        let linux = r.deck.paths.exe_dir.join("linux");
        fs::create_dir_all(&linux).unwrap();
        for p in PROGRAMS {
            fs::write(linux.join(p), p).unwrap();
        }
        let s = &mut r.deck.store.settings;
        s.insert(SERVERS.into(), json!([{"host": "dev@box", "home": "/home/dev", "repos_root": "/home/dev/repos", "remote_control": false}]));
        s.insert(MODE.into(), true.into());
        s.insert(DECK_ID.into(), "d1".into());
        let server = Arc::new(Server::default());
        let hub = r.deck.use_server(server.clone());
        hub.start();
        let mut w = World { r, server, hub };
        w.connect();
        w.r.deck.tick(T0 - 25.0);
        assert_eq!(w.hub.accounts().len(), 3);
        w.logins(logins);
        w.r.desk.set_input_idle(3600.0);
        w.r.deck.tick(T0 - 20.0);
        w
    }

    pub(crate) fn connect(&mut self) {
        until("Verbindung", || self.server.say.lock().unwrap().is_some());
        self.say(ToDeck::Hello { v: 1, now: crate::now() });
        until("steht", || self.hub.status().link == LinkState::Up);
    }

    pub(crate) fn disconnect(&self) {
        self.server.say.lock().unwrap().take().unwrap().send(vec![]).unwrap();
        until("getrennt", || self.hub.status().link != LinkState::Up);
    }

    pub(crate) fn say(&self, m: ToDeck) {
        self.server.say.lock().unwrap().as_ref().unwrap().send(encode(&m).into_bytes()).unwrap();
    }

    pub(crate) fn logins(&self, states: [LoginState; 3]) {
        let accounts: Vec<AccountLogin> = [MAIN, "a2", "a3"].iter().zip(states).map(|(id, state)| AccountLogin { id: id.to_string(), state, until: None }).collect();
        self.say(ToDeck::Logins { accounts: accounts.clone() });
        until("Anmeldestand", || self.hub.status().logins == accounts);
    }

    /// Der Server meldet, dass `slot` dort unter `account` läuft.
    pub(crate) fn runs(&self, slot: &str, account: Option<&str>) {
        let name = self.hub.slots().name_of(slot).unwrap().to_string();
        self.say(ToDeck::Live { sessions: vec![Live { name, session_id: SID.into(), account: account.map(String::from) }] });
        until("läuft unter", || self.hub.runs_as(slot) == Some(account.map(String::from)));
    }

    /// Ein Agent auf dem Server im Block B, der ein Gespräch hat und nichts tut.
    pub(crate) fn agent(&mut self) -> ServerSpec {
        self.r.deck.create_agent("B", T0 - 15.0);
        let spec = self.spec();
        agent(&self.r, "B1", 40, "idle");
        self.runs("B1", spec.account.as_ref().map(|a| a.id.as_str()));
        self.r.deck.tick(T0);
        spec
    }

    pub(crate) fn spec(&self) -> ServerSpec {
        decode::<WindowSpec>(launches(&self.r).last().unwrap().last().unwrap()).expect("Startangaben").server
    }

    /// Umziehende Chats kommen in diesem Ordner an.
    pub(crate) fn takes_in(&self, cwd: &str) {
        *self.server.landed.lock().unwrap() = Some(Landed { cwd: cwd.into(), ..Landed::default() });
    }

    /// … und mit ihnen diese Arbeiter.
    pub(crate) fn takes_crew(&self, names: &[&str]) {
        let crew = names.iter().map(|n| n.to_string()).collect();
        *self.server.landed.lock().unwrap() = Some(Landed { cwd: "/home/dev/repos/tool".into(), crew, ..Landed::default() });
    }

    pub(crate) fn takes_nothing(&self) {
        *self.server.landed.lock().unwrap() = None;
    }

    pub(crate) fn received(&self) -> Vec<Vec<u8>> {
        self.server.received.lock().unwrap().clone()
    }

    /// Bis ein fälliger Umzug begonnen hat, und bis sein neues Fenster da ist.
    pub(crate) fn settle(&mut self, at: f64) {
        self.r.deck.tick(at);
        self.r.deck.tick(at + SETTLE_S);
    }

    pub(crate) fn new_window(&mut self, pid: u32, at: f64) {
        self.r.procs.alive.lock().unwrap().clear();
        shell_at(&self.r, "B1", pid, at);
        self.r.deck.tick(at + 1.0);
        assert!(self.r.deck.acc.moves.is_empty());
    }

    pub(crate) fn entry(&self) -> Option<deck_core::accounts::SlotAccount> {
        self.r.deck.store.slot_accounts.get("B1").cloned()
    }
}

pub(crate) fn id(spec: &ServerSpec) -> &str {
    spec.account.as_ref().map_or("", |a| a.id.as_str())
}
