//! Die ständige Verbindung zum Server und alles, was das Deck über seine Sitzungen weiß.
//!
//! Ein Thread hält `deck-server feed` über ssh offen, schreibt Gemeldetes in den Spiegel
//! und verbindet sich nach jedem Abbruch neu. Er läuft nur, wenn er gebraucht wird: im
//! Remote-Modus oder solange auf dem Server noch Sitzungen dieses Decks sind.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use deck_core::paths::{load_json, save_json};
use deck_core::chats::exchange::Mail;
use deck_core::remote::Remote;
use deck_core::remote::accounts::{AccountLogin, LoginState, ServerAccount};
use deck_core::remote::launch::{retry_after, server_program};
use deck_core::remote::proto::{ServerWorker, SessionTitle, ToServer};
use deck_core::remote::slots::{FILE, RemoteSlots, fresh_name};

use serde_json::Value;

use super::bundle::Bundle;
use super::costs::CostStore;
use super::mirror::Mirror;
use super::ssh::{Problem, Ssh, exit_text};
use super::sync::engine::{Event, Syncer};
use super::sync::files::Layout;

mod budget;
mod call;
mod chats;
mod link;
mod sessions;
mod synced;
mod titles;

pub use call::is_busy;

/// Ab dann gilt eine Verbindung als gelungen, und der nächste Abbruch beginnt mit kurzen Pausen.
const STABLE: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Default)]
pub struct HubPaths {
    pub state_dir: PathBuf,
    /// `bin\linux` des Decks.
    pub linux_dir: PathBuf,
    pub claude_dir: PathBuf,
    /// Ordner des Decks (`deck_settings.json`, `worker_limits.json`).
    pub app_dir: PathBuf,
    /// Cache des Usage-Pollers.
    pub usage_dir: PathBuf,
}

const PEEK: Duration = Duration::from_secs(600);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LinkState {
    /// Wird nicht gebraucht.
    #[default]
    Off,
    Connecting,
    Up,
    Down(Problem),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Status {
    pub link: LinkState,
    /// Anmeldestand je Konto des Laptops; leer = noch nicht geprüft.
    pub logins: Vec<AccountLogin>,
}

impl Status {
    /// `None` = noch nicht geprüft.
    pub fn login(&self, account: &str) -> Option<LoginState> {
        self.logins.iter().find(|l| l.id == account).map(|l| l.state)
    }
}

type Note = Arc<dyn Fn(String) + Send + Sync>;

#[derive(Default)]
struct Inner {
    remote: Option<Remote>,
    deck_id: String,
    mode: bool,
    slots: RemoteSlots,
    status: Status,
    accounts: Vec<ServerAccount>,
    /// Sitzung → Konto, unter dem sie dort wirklich läuft.
    runs_as: BTreeMap<String, Option<String>>,
    /// Arbeiter auf dem Server, die noch nicht zu Ende sind.
    workers: Vec<ServerWorker>,
    /// Von den Chats dort, noch nicht bearbeitet.
    mail: Vec<Mail>,
    /// Steigt mit jeder Verbindung, die steht.
    links: u64,
    /// Plugins, nach denen der Server zuletzt gefragt wurde.
    plugins: Option<deck_core::remote::sync::Plugins>,
    /// Zuletzt geschickter Verbrauch ([`ToServer::Budget`]).
    budget: Option<ToServer>,
    /// Zuletzt geschickte Titel ([`ToServer::Titles`]).
    titles: BTreeMap<String, SessionTitle>,
    /// Zuletzt geschickte Kacheln ([`ToServer::Tiles`]).
    tiles: BTreeMap<String, Value>,
    /// Sitzung → verlangter Neustart (`ServerSpec::renew`).
    renews: BTreeMap<String, u64>,
    /// Fassung der Programme auf dem Server.
    stamp: String,
    out: Option<Sender<ToServer>>,
    abort: Option<Box<dyn Fn() + Send + Sync>>,
    mirror: Option<Mirror>,
    costs: Option<CostStore>,
    /// Steigt mit jeder Änderung, die eine neue Verbindung braucht.
    generation: u64,
    /// Nicht länger warten, gleich verbinden.
    hurry: bool,
    /// Bis dahin verbunden, auch wenn kein Agent dort läuft ([`Hub::check_login`]).
    peek_until: Option<Instant>,
    stop: bool,
}

impl Inner {
    fn wanted(&self) -> bool {
        let peek = self.peek_until.is_some_and(|t| Instant::now() < t);
        self.remote.is_some() && (self.mode || peek || !self.slots.sessions.is_empty() || !self.slots.kills.is_empty())
    }

    fn send(&self, m: ToServer) {
        if let Some(o) = &self.out {
            let _ = o.send(m);
        }
    }

    fn cut(&mut self) {
        self.generation += 1;
        self.out = None;
        if let Some(a) = self.abort.take() {
            a();
        }
    }
}

struct Shared {
    sync: Syncer,
    ssh: Arc<dyn Ssh>,
    paths: HubPaths,
    note: Note,
    inner: Mutex<Inner>,
    wake: Condvar,
}

#[derive(Clone)]
pub struct Hub {
    shared: Arc<Shared>,
}

impl std::fmt::Debug for Hub {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Hub")
    }
}

fn unix_now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

impl Hub {
    pub fn new(ssh: Arc<dyn Ssh>, paths: HubPaths, note: Note) -> Hub {
        let slots = load_json(&paths.state_dir.join(FILE)).and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
        let inner = Mutex::new(Inner { slots, ..Default::default() });
        Hub { shared: Arc::new(Shared { sync: Syncer::default(), ssh, paths, note, inner, wake: Condvar::new() }) }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.shared.lock()
    }

    pub fn start(&self) -> std::thread::JoinHandle<()> {
        let (s, hub) = (self.shared.clone(), self.clone());
        std::thread::spawn(move || hub.shared.sync.serve(&hub));
        let chats = self.shared.clone();
        std::thread::spawn(move || chats.serve_chats());
        std::thread::spawn(move || s.serve())
    }

    pub fn stop(&self) {
        let mut i = self.lock();
        i.stop = true;
        i.cut();
        self.shared.sync.tell(Event::Stop);
        self.shared.wake.notify_all();
    }

    /// Einstellungen übernehmen. Ein anderer Server trennt die alte Verbindung.
    pub fn configure(&self, remote: Option<Remote>, deck_id: &str, mode: bool) {
        let mut i = self.lock();
        if i.remote != remote || i.deck_id != deck_id {
            // Namen auf einem anderen Server sagen hier nichts.
            if i.remote.is_some() && i.remote.as_ref().map(|r| &r.host) != remote.as_ref().map(|r| &r.host) {
                i.slots = RemoteSlots::default();
                self.shared.save(&i);
            }
            (i.status, i.mirror, i.runs_as) = (Status::default(), None, BTreeMap::new());
            i.workers.clear();
            (i.remote, i.deck_id) = (remote, deck_id.to_string());
            i.cut();
        }
        i.mode = mode;
        self.shared.wake.notify_all();
    }

    pub fn status(&self) -> Status {
        self.lock().status.clone()
    }

    pub fn slots(&self) -> RemoteSlots {
        self.lock().slots.clone()
    }

    /// Fassung der Server-Programme; auch schon, bevor eine Verbindung steht.
    pub fn stamp(&self) -> Result<String, String> {
        if self.lock().stamp.is_empty() {
            let b = Bundle::load(&self.shared.paths.linux_dir, &self.shared.paths.claude_dir)?;
            self.lock().stamp = b.stamp;
        }
        Ok(self.lock().stamp.clone())
    }

    /// Die Programme auf den Server bringen, falls sie dort fehlen (ohne ständige Verbindung).
    pub fn ensure_programs(&self, remote: &Remote) -> Result<(), String> {
        let b = Bundle::load(&self.shared.paths.linux_dir, &self.shared.paths.claude_dir)?;
        let there = self.shared.ssh.run(&remote.host, &format!("test -x {}", server_program(&b.stamp)), b"", Duration::from_secs(30))?;
        if there.code != 0 {
            b.upload(&*self.shared.ssh, &remote.host).map_err(|(p, e)| format!("{}: {e}", p.code()))?;
        }
        self.lock().stamp = b.stamp;
        Ok(())
    }

    /// Die Konten des Laptops. Der Server legt danach an und räumt weg, was sich änderte.
    pub fn set_accounts(&self, accounts: Vec<ServerAccount>) {
        let mut i = self.lock();
        if i.accounts != accounts {
            // Unter derselben Id jemand anders: ob der dort angemeldet ist, sagt erst der Server.
            let same = |a: &ServerAccount| i.accounts.iter().any(|b| b.id == a.id && (&b.owner, b.only) == (&a.owner, a.only));
            let kept: Vec<_> = i.status.logins.iter().filter(|l| accounts.iter().any(|a| a.id == l.id && same(a))).cloned().collect();
            i.status.logins = kept;
            i.accounts = accounts.clone();
            i.send(ToServer::Accounts { accounts });
            self.shared.send_budget(&mut i);
        }
    }

    pub fn accounts(&self) -> Vec<ServerAccount> {
        self.lock().accounts.clone()
    }

    /// Unter welchem Konto die Sitzung im Slot läuft; `None` = der Server hat es noch nicht
    /// gemeldet, `Some(None)` = unter keinem Konto dieses Laptops.
    pub fn runs_as(&self, slot: &str) -> Option<Option<String>> {
        let i = self.lock();
        i.runs_as.get(i.slots.name_of(slot)?).cloned()
    }

    /// Die Arbeiter auf dem Server, die noch nicht zu Ende sind.
    pub fn workers(&self) -> Vec<ServerWorker> {
        self.lock().workers.clone()
    }

    /// Den Anmeldestand neu holen.
    pub fn check_login(&self) {
        self.peek();
        self.lock().send(ToServer::CheckLogin);
    }

    /// Eine Weile verbunden sein, auch ohne Agenten dort: die Einstellungen zeigen den Stand.
    pub fn peek(&self) {
        self.lock().peek_until = Some(Instant::now() + PEEK);
        self.shared.wake.notify_all();
    }

    pub fn retry_now(&self) {
        self.lock().hurry = true;
        self.shared.wake.notify_all();
    }
}

/// Warum ein Durchgang endete.
enum End {
    /// Umgestellt oder beendet: ohne Pause weiter.
    Cut,
    Lost(Problem, String),
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn save(&self, i: &Inner) {
        let v = serde_json::to_value(&i.slots).unwrap_or_default();
        if let Err(e) = save_json(&self.paths.state_dir.join(FILE), &v) {
            (self.note)(format!("REMOTE_SLOTS_UNSAVED: {:?}", e.kind()));
        }
    }

    fn serve(&self) {
        let mut tries = 0;
        let mut reported = None;
        loop {
            let (remote, deck, generation) = {
                let mut i = self.lock();
                while !i.stop && !i.wanted() {
                    i.status.link = LinkState::Off;
                    i = self.wake.wait(i).unwrap_or_else(|e| e.into_inner());
                }
                let Some(r) = i.remote.clone().filter(|_| !i.stop) else { return };
                if i.status.link == LinkState::Off {
                    i.status.link = LinkState::Connecting;
                }
                i.hurry = false;
                (r, i.deck_id.clone(), i.generation)
            };
            let began = Instant::now();
            let end = self.connect(&remote, &deck, generation);
            self.sync.tell(Event::Down);
            let mut i = self.lock();
            (i.out, i.abort) = (None, None);
            if let Some(m) = &mut i.mirror {
                m.save();
            }
            let End::Lost(problem, why) = end else { continue };
            if i.generation != generation {
                continue;
            }
            let was_up = i.status.link == LinkState::Up;
            i.status.link = LinkState::Down(problem);
            tries = if was_up && began.elapsed() > STABLE { 0 } else { tries + 1 };
            // Nur Wechsel melden, nicht jeden Versuch.
            if was_up || reported != Some(problem) {
                (self.note)(format!("{}: {why}", problem.code()));
                reported = Some(problem);
            }
            let until = Instant::now() + Duration::from_secs(retry_after(tries));
            while !i.stop && !i.hurry && i.generation == generation {
                let left = until.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    break;
                }
                i = self.wake.wait_timeout(i, left).unwrap_or_else(|e| e.into_inner()).0;
            }
        }
    }
}

#[cfg(test)]
mod tests;
