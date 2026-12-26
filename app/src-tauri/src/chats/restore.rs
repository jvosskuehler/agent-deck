//! Chats nach einem Neustart des Rechners wiederherstellen: die App-Seite von
//! `deck_core::restore` (Abbild) und `deck_core::restore_plan` (Entscheidung, Folge).
//!
//! Beim Start ([`Deck::plan_restore`], vor der Standby-Ablage): Abbild lesen, entscheiden,
//! Weggelegte wieder in `standby.json` eintragen, Konten setzen, Warteschlange füllen.
//! Je Takt: die Warteschlange antreiben ([`Deck::drive_restores`]) und das Abbild aus der
//! Ansicht nachführen ([`Deck::sync_restore`], `restore_sync.rs`). Das Sitzungsende meldet ein eigener
//! Thread ([`watch_session_end`]).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use deck_core::account_rules::agent_account;
use deck_core::accounts::MAIN;
use deck_core::agent_flags::{flags, valid_session};
use deck_core::claude::exit_reason::exit_text;
use deck_core::paths::{load_json, save_json};
use deck_core::restore::{self, Env, SessionKey, Shell, Snapshot, Tracker};
use deck_core::restore_plan::{Context, Event, LANDED_CHECK_S, Plan, Queue, decide, log_line, restore_prompt};
use deck_core::standby::{self, Parked, Side};
use deck_core::view::DeckView;
use deck_win::session::SessionEnd;

use crate::applog::note;
use crate::deck::Deck;

/// Systemstart und Anmeldung; Tests reichen eine Attrappe herein.
pub trait SystemSession: Send + Sync {
    fn key(&self) -> SessionKey;
}

pub struct WindowsSession;

impl SystemSession for WindowsSession {
    fn key(&self) -> SessionKey {
        SessionKey { boot: deck_win::session::boot_time(), logon: deck_win::session::logon_time() }
    }
}

const NOTHING: u8 = 0;
pub(crate) const ENDING: u8 = 1;
pub(crate) const CANCELLED: u8 = 2;

/// Zustand des Wiederherstellens im Deck.
pub struct Restore {
    pub tracker: Tracker,
    pub queue: Queue,
    pub session: Arc<dyn SystemSession>,
    /// Die Sitzung dieses Laufs, beim Start einmal gefragt.
    pub key: SessionKey,
    /// Wer auf welcher Seite der Ablage liegt (`standby::Shelf::hand_to`).
    pub sides: BTreeMap<String, Side>,
    /// Vom Thread des Sitzungsendes gesetzt, vom Takt übernommen.
    pub ending: Arc<AtomicU8>,
    /// Slot → wann sein Fortsetzen als gescheitert erkannt wurde (Anzeige auf der Kachel).
    pub failed: BTreeMap<String, f64>,
    /// Eben wiederhergestellt: (Slot, wann seine Shell kam) für die Prüfung auf claude.
    checks: Vec<(String, f64)>,
    /// Aus der Ablage zu nehmen: Weggelegte, die unter neuem Namen sichtbar aufgingen.
    pub unpark: Vec<String>,
    /// Slot → Ordner, mit dem das Deck sein Fenster in diesem Lauf öffnete.
    pub started_in: BTreeMap<String, String>,
    planned: bool,
    write_failing: bool,
}

impl Default for Restore {
    fn default() -> Restore {
        Restore {
            tracker: Tracker::default(),
            queue: Queue::default(),
            session: Arc::new(WindowsSession),
            key: SessionKey::default(),
            sides: BTreeMap::new(),
            ending: Arc::new(AtomicU8::new(NOTHING)),
            failed: BTreeMap::new(),
            checks: Vec::new(),
            unpark: Vec::new(),
            started_in: BTreeMap::new(),
            planned: false,
            write_failing: false,
        }
    }
}

fn short(sid: &str) -> &str {
    sid.get(..8).unwrap_or(sid)
}

impl Deck {
    fn restore_file(&self) -> std::path::PathBuf {
        self.paths.app_dir.join(restore::FILE)
    }

    /// Beim Start, vor der Standby-Ablage und vor dem ersten Takt: wer kommt zurück?
    /// Ein zweiter Aufruf tut nichts.
    pub fn plan_restore(&mut self, now: f64) {
        if std::mem::replace(&mut self.restore.planned, true) {
            return;
        }
        let mut snap = Snapshot::load(load_json(&self.restore_file()));
        if self.free_server_agents() {
            snap.chats.iter_mut().filter(|c| c.env == Env::Remote).for_each(|c| c.account = None);
        }
        let key = self.restore.session.key();
        self.restore.key = key;
        let envs = self.envs();
        let decision = {
            let wt = &self.wt;
            let open = |b: &str| wt.has(b);
            let alive = |s: &Shell| wt.shell_alive(s.pid, s.created);
            let cx = Context { session: key, envs: &envs, block_open: &open, alive: &alive };
            decide(&snap, &cx)
        };
        if !snap.chats.is_empty() {
            note(format!("Sitzung von Windows: Start {:.0}, Anmeldung {:.0} (Abbild von Start {:.0}, Anmeldung {:.0})", key.boot, key.logon, snap.session.boot, snap.session.logon));
        }
        if let Some(line) = log_line(&decision) {
            note(line);
        }
        for p in &decision.plans {
            self.store.set_slot_account(&p.chat.slot, p.chat.account.clone());
        }
        let hidden: Vec<(String, Side)> = decision.plans.iter().filter(|p| p.hidden).filter_map(|p| Some((p.chat.slot.clone(), p.chat.side?))).collect();
        if !hidden.is_empty() {
            self.park_restored(&hidden, now);
        }
        // Weiterlaufende Agenten öffnete das vorige Deck: ihr Ordner steht nur im Abbild.
        for c in &snap.chats {
            if let (Some(s), Some(dir)) = (&c.shell, &c.cwd)
                && self.wt.shell_alive(s.pid, s.created)
            {
                self.restore.started_in.insert(c.slot.clone(), dir.clone());
            }
        }
        let mut tracker = Tracker::new(snap);
        // Einfrieren und Halten galten dem letzten Lauf; dieser trägt wieder aus.
        tracker.start_run();
        tracker.mark_restoring(&decision.plans.iter().map(|p| p.chat.clone()).collect::<Vec<_>>());
        self.restore.tracker = tracker;
        let steady = self.steady_now(now);
        self.restore.queue = Queue::new(decision.plans, steady);
        self.hand_holds_to_host();
    }

    /// Weggelegte wieder in `standby.json`: beim Herunterfahren hat die Ablage sie womöglich
    /// schon ausgetragen (ihre Shell war tot). Die Ablage liest die Datei gleich danach.
    fn park_restored(&self, hidden: &[(String, Side)], now: f64) {
        let file = self.paths.app_dir.join(standby::FILE);
        let mut parked = Parked::load(load_json(&file));
        for (slot, side) in hidden {
            if parked.side_of(slot) != Some(*side) {
                parked.park(slot, *side, now);
            }
        }
        let saved = serde_json::to_value(&parked).map_err(|e| e.to_string()).and_then(|v| save_json(&file, &v).map_err(|e| format!("{:?}", e.kind())));
        if let Err(e) = saved {
            note(format!("Wiederherstellen: Ablage nicht gespeichert ({e}), die Weggelegten gehen sichtbar auf"));
        }
    }

    /// Die Warteschlange einen Schritt weiter: höchstens ein Fenster auf einmal. Fristen
    /// auf `steady` (Uhr ohne Sprünge), die Anzeige des Scheiterns auf der Wanduhr.
    pub fn drive_restores(&mut self, now: f64, steady: f64) {
        self.check_restored(now, steady);
        if self.restore.queue.is_empty() || self.restore.tracker.frozen() {
            return;
        }
        let alive: Vec<String> = self.wt.alive_slots().into_keys().collect();
        let (events, next) = self.restore.queue.step(steady, |s| alive.iter().any(|a| a == s));
        for e in events {
            match e {
                Event::Confirmed(p, name) => {
                    note(format!("{name} wiederhergestellt (Session {}, vorher {})", short(&p.chat.session_id), p.chat.slot));
                    self.restore.checks.push((name, steady));
                }
                Event::Found(p) => {
                    note(format!("{} war schon offen (von Windows Terminal wiederhergestellt), wird nicht noch einmal geöffnet", p.chat.slot));
                    if p.hidden
                        && let Some(h) = crate::wt_tiles::hwnd_of(self.desktop.as_ref(), &p.chat.slot)
                    {
                        let _ = self.desktop.set_visible(h, false);
                    }
                    self.restore.checks.push((p.chat.slot, steady));
                }
                Event::GaveUp(p, tries) => note(format!("{} nicht wiederhergestellt: nach {tries} Versuchen kein Fenster", p.chat.slot)),
            }
        }
        if let Some(i) = next {
            let plan = self.restore.queue.plan(i).clone();
            let name = self.launch_restored(&plan, steady);
            self.restore.queue.launched(i, name, steady);
        }
    }

    /// Das Fenster öffnen, unter dem Konto, unter dem der Chat lief. Ohne Gespräch startet
    /// er frisch an seinem Platz.
    fn launch_restored(&mut self, p: &Plan, now: f64) -> Option<String> {
        let c = &p.chat;
        let session = Some(c.session_id.trim()).filter(|s| valid_session(s));
        let args = match session {
            Some(sid) => self.resume_flags(sid, c.model.as_deref(), c.effort.as_deref(), c.mode.as_deref()),
            None => flags(None, self.chosen_model().as_deref(), self.chosen_effort(), None),
        };
        let prompt = (p.nudge && session.is_some()).then(|| restore_prompt(self.lang));
        let accounts = self.account_list();
        // Das Konto aus dem Abbild, nicht aus `slot_account.json`: dort kann inzwischen ein
        // anderer Agent unter dem Namen stehen.
        let running = agent_account(c.account.as_ref(), MAIN, &accounts).running;
        let running = if c.env == Env::Remote { self.server_start(&running, &accounts, crate::now()) } else { running };
        let account = self.launch_account_in(c.env, &running, &accounts);
        let name = self.wt.reopen_agent(c.env, &c.block, &c.slot, c.cwd.as_deref(), &args, prompt, account.as_ref(), p.hidden);
        let Some(n) = &name else {
            note(format!("{}: Wiederherstellen nicht gestartet (Block {} nicht verbunden oder Flags unbrauchbar)", c.slot, c.block));
            return None;
        };
        self.note_started_in(n, c.cwd.as_deref(), &c.block);
        if let Some(sid) = session {
            self.resume_memo.record(sid, now);
            // Nach `--resume` meldet kein Hook die Session neu: die alte Zustandsdatei bleibt.
            self.acc.sessions.insert(n.clone(), sid.to_string());
            if c.env != Env::Remote {
                self.acc.carry.insert(n.clone());
            }
        }
        if *n != c.slot {
            note(format!("{}: Name vergeben, geht als {n} auf", c.slot));
            self.restore.tracker.launched_as(&c.slot, n);
            // Der alte Name gehört jetzt einem anderen: dessen Eintrag bleibt.
            if self.store.slot_accounts.get(&c.slot) == c.account.as_ref() && !self.wt.name_in_use(&c.slot) {
                self.store.set_slot_account(&c.slot, None);
            }
            self.store.set_slot_account(n, c.account.clone());
            // Unter neuem Namen geht er sichtbar auf (`reopen_agent`): raus aus der Ablage.
            if p.hidden {
                self.restore.unpark.push(c.slot.clone());
            }
        }
        name
    }

    /// Kurz nach dem Aufgehen: läuft in der Shell noch claude? Ein gescheitertes
    /// `--resume` endet sofort; die Kachel sagt es, ein zweiter Versuch käme genauso.
    fn check_restored(&mut self, now: f64, steady: f64) {
        for (slot, at) in std::mem::take(&mut self.restore.checks) {
            if steady - at < LANDED_CHECK_S {
                self.restore.checks.push((slot, at));
            } else if self.wt.env_of(&slot) != Env::Remote && self.wt.shell_has_child(&slot) == Some(false) {
                note(format!("{slot}: nach dem Wiederherstellen läuft in seinem Fenster kein claude, das Fortsetzen ist gescheitert ({}, der Grund steht im Fenster)", exit_text(&self.paths.state_dir, &slot)));
                self.restore.failed.insert(slot, now);
            }
        }
        if self.restore.failed.is_empty() {
            return;
        }
        let alive: BTreeSet<String> = self.wt.alive_slots().into_keys().collect();
        let ts = |s: &str| self.states.get(s).and_then(|st| deck_core::field::number(st.get("ts")));
        // Weg ist die Anzeige, sobald der Slot zu ist oder sich wieder etwas meldet.
        let gone: Vec<String> = self.restore.failed.iter().filter(|(s, at)| !alive.contains(*s) || ts(s).is_some_and(|t| t > **at)).map(|(s, _)| s.clone()).collect();
        for s in gone {
            self.restore.failed.remove(&s);
        }
    }

    /// Die Kachel eines gescheiterten Fortsetzens sagt es.
    pub fn mark_failed_restores(&self, view: &mut DeckView) {
        if self.restore.failed.is_empty() {
            return;
        }
        let label = self.lang.l("Fortsetzen gescheitert", "Resume failed");
        for t in view.blocks.iter_mut().flat_map(|b| b.tiles.iter_mut()).filter(|t| self.restore.failed.contains_key(&t.slot)) {
            t.status_label = label.to_string();
        }
    }

    pub(crate) fn write_restore(&mut self) {
        let Some(v) = self.restore.tracker.take_write() else { return };
        match save_json(&self.restore_file(), &v) {
            Ok(()) if self.restore.write_failing => {
                self.restore.write_failing = false;
                note("Abbild der Chats wieder gespeichert");
            }
            Ok(()) => {}
            Err(e) => {
                self.restore.tracker.write_failed();
                if !std::mem::replace(&mut self.restore.write_failing, true) {
                    note(format!("Abbild der Chats nicht gespeichert ({:?})", e.kind()));
                }
            }
        }
    }

    /// Eine Meldung des Sitzungsendes übernehmen (aus dem Takt und vom Thread selbst).
    pub fn apply_session_end(&mut self, now: f64) {
        match self.restore.ending.swap(NOTHING, Ordering::SeqCst) {
            ENDING if !self.restore.tracker.frozen() => {
                self.restore.tracker.freeze(now);
                note(format!("Sitzungsende gemeldet: Abbild mit {} Chats eingefroren", self.restore.tracker.snapshot().chats.len()));
                self.write_restore();
            }
            CANCELLED if self.restore.tracker.frozen() => {
                self.restore.tracker.thaw();
                note("Sitzungsende abgebrochen: Abbild der Chats läuft weiter");
                self.write_restore();
            }
            _ => {}
        }
    }

    /// Ein per Fensterkreuz geschlossener Chat (aus `crash_resume.rs`).
    pub fn restore_closed_by_user(&mut self, slot: &str, now: f64) {
        self.remember_closed(slot, now);
        self.restore.tracker.closed_by_user(slot, now);
    }

    /// Endet die Sitzung gerade? Dann setzt niemand Chats fort, sie bleiben im Abbild.
    pub fn session_ending(&self) -> bool {
        self.restore.tracker.frozen()
    }
}

/// Beim Start: Abmelden und Herunterfahren mitbekommen. Die Meldung wird sofort ins
/// Abbild übernommen, wenn das Deck frei ist (Windows wartet nur ein paar Sekunden),
/// sonst im nächsten Takt.
pub fn watch_session_end(app: &tauri::AppHandle) {
    let app = app.clone();
    let flag = crate::state::lock(&crate::state::shared(&app).deck).restore.ending.clone();
    let started = deck_win::session::watch_end(move |e| {
        let code = match e {
            SessionEnd::Query | SessionEnd::Ending => ENDING,
            SessionEnd::Cancelled => CANCELLED,
        };
        flag.store(code, Ordering::SeqCst);
        let s = crate::state::shared(&app);
        let until = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while std::time::Instant::now() < until {
            match s.deck.try_lock() {
                Ok(mut d) => return d.apply_session_end(crate::now()),
                Err(std::sync::TryLockError::Poisoned(p)) => return p.into_inner().apply_session_end(crate::now()),
                Err(std::sync::TryLockError::WouldBlock) => std::thread::sleep(std::time::Duration::from_millis(20)),
            }
        }
    });
    if let Err(e) = started {
        note(format!("Sitzungsende wird nicht gemeldet ({e}); das Abbild der Chats hält sich dann an die Frist"));
    }
}
