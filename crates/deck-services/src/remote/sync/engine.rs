//! Wann abgeglichen wird: nach jedem Verbinden, wenn sich hier oder dort etwas ändert, und auf
//! Wunsch. Ein eigener Thread, damit die Verbindung nie auf git oder ssh wartet.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use deck_core::remote::sync::ask::{Ask, Port, Repos};
use deck_core::remote::sync::Plugins;
use deck_core::remote::view::{SyncNote, SyncNoteKind, SyncView};
use serde_json::Value;

use super::files::Layout;
use super::store::Store;
use super::tunnels::Tunnels;
use super::{projects, run};
use crate::remote::hub::Hub;

/// So oft wird nachgesehen, ob sich hier etwas geändert hat.
const LOOK_EVERY: Duration = Duration::from_secs(30);
/// So oft verbindet er sich von sich aus, wenn gerade kein Agent dort läuft.
const CONNECT_EVERY: Duration = Duration::from_secs(3600);
const REPOS_EVERY: Duration = Duration::from_secs(3600);
/// Eine Änderung kommt selten allein: so lange muss Ruhe sein.
const SETTLE: Duration = Duration::from_secs(3);

pub enum Event {
    Up,
    Down,
    Memories(String),
    Ask(Ask),
    Out(BTreeMap<String, String>),
    Ports(Vec<Port>),
    /// Eingestellt oder verlangt; `true` = auch, wenn dabei viel verschwindet.
    Now(bool),
    Stop,
}

#[derive(Default)]
struct Shown {
    layout: Option<Layout>,
    view: SyncView,
    /// Hinweise je Quelle, damit eine die andere nicht löscht.
    notes: BTreeMap<&'static str, Vec<SyncNote>>,
    fetched: BTreeMap<String, (String, usize)>,
    repos_at: Option<Instant>,
}

/// Was Hub, Fenster und Thread teilen.
#[derive(Clone)]
pub struct Syncer {
    shown: Arc<Mutex<Shown>>,
    tx: Sender<Event>,
    rx: Arc<Mutex<Option<Receiver<Event>>>>,
}

impl Default for Syncer {
    fn default() -> Syncer {
        let (tx, rx) = channel();
        Syncer { shown: Arc::default(), tx, rx: Arc::new(Mutex::new(Some(rx))) }
    }
}

fn notes(kind: SyncNoteKind, all: impl IntoIterator<Item = String>) -> Vec<SyncNote> {
    all.into_iter().map(|what| SyncNote { kind, what }).collect()
}

impl Syncer {
    fn lock(&self) -> MutexGuard<'_, Shown> {
        self.shown.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn tell(&self, e: Event) {
        let _ = self.tx.send(e);
    }

    /// Einschalten, ändern oder (`None`) ausschalten. `true` = es hat sich etwas geändert.
    pub fn configure(&self, layout: Option<Layout>) -> bool {
        let mut s = self.lock();
        let changed = s.layout != layout;
        if changed {
            *s = Shown { view: SyncView { on: layout.is_some(), ..SyncView::default() }, layout, ..Shown::default() };
        }
        changed
    }

    pub fn is_on(&self) -> bool {
        self.lock().layout.is_some()
    }

    pub fn view(&self) -> SyncView {
        let s = self.lock();
        SyncView { notes: s.notes.values().flatten().cloned().collect(), branches: s.fetched.values().map(|f| f.1 as u32).sum(), ..s.view.clone() }
    }

    fn layout(&self) -> Option<Layout> {
        self.lock().layout.clone()
    }

    fn note(&self, from: &'static str, all: Vec<SyncNote>) {
        self.lock().notes.insert(from, all);
    }

    /// Läuft, bis das Deck endet.
    pub fn serve(&self, hub: &Hub) {
        let Some(rx) = self.rx.lock().unwrap_or_else(|e| e.into_inner()).take() else { return };
        let mut w = Work { sync: self.clone(), hub: hub.clone(), up: false, due: None, force: false, here: String::new(), there: String::new(), tunnels: Tunnels::default(), last_error: String::new(), looked: Instant::now(), connected: Instant::now(), asked: BTreeSet::new() };
        loop {
            let wait = w.due.map_or(LOOK_EVERY, |d| d.saturating_duration_since(Instant::now())).min(LOOK_EVERY);
            match rx.recv_timeout(wait) {
                Ok(Event::Stop) | Err(RecvTimeoutError::Disconnected) => return,
                Ok(e) => w.take(e),
                Err(RecvTimeoutError::Timeout) => {}
            }
            w.look();
            if w.up && w.due.is_some_and(|d| d <= Instant::now()) {
                w.due = None;
                w.files();
            }
        }
    }
}

struct Work {
    sync: Syncer,
    hub: Hub,
    up: bool,
    due: Option<Instant>,
    force: bool,
    /// Stand hier und dort nach dem letzten Abgleich.
    here: String,
    there: String,
    tunnels: Tunnels,
    last_error: String,
    looked: Instant,
    connected: Instant,
    asked: BTreeSet<String>,
}

impl Work {
    fn soon(&mut self) {
        self.due = Some(Instant::now() + SETTLE);
    }

    fn take(&mut self, e: Event) {
        let Some(layout) = self.sync.layout() else {
            self.tunnels.clear();
            self.up = matches!(e, Event::Up) || self.up && !matches!(e, Event::Down);
            return;
        };
        match e {
            Event::Up => {
                (self.up, self.due) = (true, Some(Instant::now()));
                self.repos(&layout);
            }
            Event::Down => {
                self.up = false;
                self.tunnels.clear();
                self.show_ports();
            }
            Event::Now(force) => {
                (self.due, self.force) = (Some(Instant::now()), force);
                self.connect();
                if force {
                    self.sync.lock().repos_at = None;
                }
                self.repos(&layout);
            }
            Event::Memories(stamp) => {
                if stamp != self.there {
                    self.there = stamp;
                    self.soon();
                }
            }
            Event::Ask(ask) => {
                if self.asked.insert(ask.id.clone()) {
                    let hub = self.hub.clone();
                    std::thread::spawn(move || {
                        if let Err(e) = projects::answer(&hub, &layout, &ask) {
                            hub.report(format!("REMOTE_ASK_FAILED: {e}"));
                        }
                    });
                }
            }
            Event::Out(all) => self.fetch(layout, &all),
            Event::Ports(all) => {
                for e in self.hub.with_ssh(|ssh| self.tunnels.set(ssh, &layout.remote.host, &all)) {
                    self.hub.report(e);
                }
                self.show_ports();
            }
            Event::Stop => {}
        }
    }

    fn show_ports(&self) {
        self.sync.lock().view.ports = self.tunnels.ports();
        self.sync.note("ports", notes(SyncNoteKind::PortBusy, self.tunnels.busy().into_iter().map(|p| p.to_string())));
    }

    /// Ohne Agenten dort ruht die Verbindung; für den Abgleich steht sie eine Weile.
    fn connect(&mut self) {
        if !self.up {
            self.connected = Instant::now();
            self.hub.peek();
        }
    }

    fn look(&mut self) {
        if self.looked.elapsed() < LOOK_EVERY {
            return;
        }
        self.looked = Instant::now();
        let Some(l) = self.sync.layout() else { return };
        if !self.up {
            if self.connected.elapsed() > CONNECT_EVERY {
                self.connect();
            }
            return;
        }
        if self.hub.with_ssh(|ssh| self.tunnels.repair(ssh, &l.remote.host)) {
            self.show_ports();
        }
        // Ein Lesefehler hier kommt beim Abgleich noch einmal und steht dann im Fenster.
        if l.stamp().is_ok_and(|s| s != self.here) && self.due.is_none() {
            self.soon();
        }
        self.repos(&l);
    }

    fn files(&mut self) {
        let Some(l) = self.sync.layout() else { return };
        self.sync.lock().view.running = true;
        let stamp = l.stamp().unwrap_or_default();
        let mut store = Store::open(self.hub.sync_dir(&l.remote.host));
        let done = run(&self.hub, &l, &mut store, std::mem::take(&mut self.force));
        let plugins = done.is_ok().then(|| plugins(&l, &self.hub));
        let mut error = String::new();
        let news = match done {
            Ok(r) => {
                // Eigene Änderungen hier sind kein Anlass für den nächsten Durchgang, höchstens einen.
                self.here = if r.here > 0 { l.stamp().unwrap_or_default() } else { stamp };
                if r.there + r.here > 0 {
                    self.hub.report(format!("Abgleich: {} Dateien auf dem Server, {} hier geändert", r.there, r.here));
                }
                self.sync.lock().view.last = Some(chrono::Utc::now().timestamp() as f64);
                notes(SyncNoteKind::HookLeft, r.left)
            }
            Err(e) => {
                error.clone_from(&e);
                self.due = Some(Instant::now() + LOOK_EVERY * 4);
                notes(SyncNoteKind::Failed, [e])
            }
        };
        // Ein Fehler, der bleibt, steht nur einmal im Protokoll.
        if !error.is_empty() && error != self.last_error {
            self.hub.report(error.clone());
        }
        self.last_error = error;
        self.sync.lock().view.running = false;
        self.sync.note("files", news);
        if let Some(p) = plugins {
            self.sync.note("plugins", p);
        }
    }

    fn repos(&self, l: &Layout) {
        {
            let mut s = self.sync.lock();
            if !self.up || l.local_root.is_empty() || s.repos_at.is_some_and(|t| t.elapsed() < REPOS_EVERY) {
                return;
            }
            s.repos_at = Some(Instant::now());
        }
        let (hub, sync, l) = (self.hub.clone(), self.sync.clone(), l.clone());
        std::thread::spawn(move || {
            let all = projects::repos(std::path::Path::new(&l.local_root));
            let news = match hub.repos(&Repos { root: l.remote.repos_root.clone(), all, author: projects::author() }) {
                Ok(r) => {
                    if !r.cloned.is_empty() {
                        hub.report(format!("Repos auf den Server geholt: {}", r.cloned.join(", ")));
                    }
                    for (path, why) in &r.failed {
                        hub.report(format!("REMOTE_REPO_FAILED: {path}: {why}"));
                    }
                    notes(SyncNoteKind::RepoFailed, r.failed.into_iter().map(|f| f.0))
                }
                Err(e) => {
                    hub.report(format!("REMOTE_REPOS_FAILED: {e}"));
                    // Beim nächsten Blick noch einmal, nicht erst in einer Stunde.
                    sync.lock().repos_at = None;
                    return;
                }
            };
            sync.note("repos", news);
        });
    }

    fn fetch(&self, l: Layout, all: &BTreeMap<String, String>) {
        let todo: Vec<(String, String)> = {
            let s = self.sync.lock();
            let news = all.iter().filter(|(r, stamp)| s.fetched.get(*r).map(|f| &f.0) != Some(stamp)).map(|(r, s)| (r.clone(), s.clone()));
            // Dort erledigt: hier sollen die Branches auch weg.
            // Geholt in einem früheren Lauf des Decks zählt auch.
            let old = projects::fetched_before(std::path::Path::new(&l.local_root)).into_iter().chain(s.fetched.iter().filter(|(_, f)| f.1 > 0).map(|(r, _)| r.clone()));
            let old: BTreeSet<String> = old.filter(|r| !all.contains_key(r)).collect();
            news.chain(old.into_iter().map(|r| (r, String::new()))).collect()
        };
        if todo.is_empty() {
            return;
        }
        let (hub, sync) = (self.hub.clone(), self.sync.clone());
        std::thread::spawn(move || {
            for (repo, stamp) in todo {
                match projects::fetch(&hub, &l, &repo) {
                    Ok(n) => drop(sync.lock().fetched.insert(repo, (stamp, n.unwrap_or(0)))),
                    Err(e) => hub.report(format!("REMOTE_FETCH_FAILED: {repo}: {e}")),
                }
            }
        });
    }
}

/// Eingeschaltete Plugins des Laptops, soweit ihr Marktplatz öffentlich zu holen ist.
fn wanted_plugins(l: &Layout) -> Plugins {
    let json = |p: &str| deck_core::paths::load_json(&l.claude_dir.join(p)).unwrap_or_default();
    let on = json("settings.json");
    let installed = json("plugins\\installed_plugins.json");
    let is_installed = |id: &str| installed.get("plugins").and_then(|p| p.get(id)).is_some();
    let wanted = on.get("enabledPlugins").and_then(Value::as_object).into_iter().flatten().filter(|(id, v)| v.as_bool() == Some(true) && is_installed(id)).map(|(id, _)| id.clone()).collect();
    let source = |v: &Value| {
        let s = v.get("source")?;
        let text = |k: &str| s.get(k).and_then(Value::as_str);
        match text("source")? {
            "github" => text("repo").map(|r| text("ref").map_or_else(|| r.to_string(), |f| format!("{r}@{f}"))),
            "git" | "url" => text("url").map(String::from),
            _ => None,
        }
    };
    let markets = json("plugins\\known_marketplaces.json").as_object().into_iter().flatten().filter_map(|(k, v)| Some((k.clone(), source(v)?))).collect();
    Plugins { markets, wanted }
}

fn plugins(l: &Layout, hub: &Hub) -> Vec<SyncNote> {
    let p = wanted_plugins(l);
    if p.wanted.is_empty() || !hub.plugins_changed(&p) {
        return Vec::new();
    }
    match hub.plugins(&p) {
        Ok(bad) => notes(SyncNoteKind::PluginFailed, bad),
        Err(e) => {
            hub.report(format!("REMOTE_PLUGINS_FAILED: {e}"));
            Vec::new()
        }
    }
}
