//! Kachelmenü „Auf den Server umziehen“: ein laufender Chat geht im selben Slot auf dem
//! Server weiter, mit seinem Gespräch und den Checkouts, in denen er arbeitet
//! (`deck_services::remote::moving`). Auf dem Laptop bleibt alles liegen.
//!
//! * **Sanft** wartet, bis Antwort und Unteragenten fertig sind, auf Arbeiter höchstens
//!   [`PATIENCE_S`]. Wer dann noch läuft, hält nach dem nächsten Schritt an und kommt mit
//!   (`crew.rs`).
//! * **Sofort** bricht die Antwort mit Esc ab, hält die Arbeiter an und stößt den Chat drüben
//!   wieder an.
//!
//! Kopiert wird, während der Chat hier noch offen ist. Kam währenddessen etwas dazu, beginnt
//! das Kopieren von vorn; erst wenn drüben alles steht, wechselt das Fenster
//! (`WtHost::restart_agent`, abgeräumt von `Deck::settle_moves`).

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use deck_core::account_rules::{after_crew_prompt, after_move, after_server_prompt};
use deck_core::account_wait::MoveWait;
use deck_core::accounts;
use deck_core::claude::summary_cache::transcript_path;
use deck_core::deck_view::{chat_worktree, slot_dirs, to_status};
use deck_core::field::text;
use deck_core::paths::{atomic_write, state_path};
use deck_core::quiet_tile;
use deck_core::remote::accounts::LoginState;
use deck_core::remote::moving::Landed;
use deck_core::restore::{Env, Shell};
use deck_core::slot_state::clear_state;
use deck_core::view::{DeckView, Status};
use deck_core::worker::record::Phase as Stage;
use deck_core::wsl::AgentEnv;
use deck_services::remote::hub::LinkState;
use deck_services::remote::moving::{Chat, send};

use crate::account_moves::Move;
use crate::applog::note;
use crate::crew::Held;
use crate::deck::Deck;

/// So lange (s) nach Esc schreibt Claude noch am Gespräch.
const AFTER_ESC_S: f64 = 2.0;
/// So lange (s) dürfen Arbeiter bei „Sanft“ noch fertig werden.
const PATIENCE_S: f64 = 1800.0;
/// „Sofort“ gibt ohne Verbindung nach dieser Zeit (s) auf; „Sanft“ wartet weiter.
const LINK_WAIT_S: f64 = 60.0;
/// So oft beginnt das Kopieren bei „Sofort“ höchstens von vorn.
const ROUNDS: u32 = 5;
/// So lange (s) sagt die Kachel, dass es nicht ging.
const FAILED_S: f64 = 60.0;

const NO_ACCOUNT: &str = "REMOTE_MOVE_NO_ACCOUNT";
const OFFLINE: &str = "REMOTE_UNREACHABLE";

type Outcome = Arc<Mutex<Option<Result<Landed, String>>>>;

enum Phase {
    Waiting,
    /// Kopiert wird das Gespräch, wie es bei `len` Bytes stand.
    Packing { done: Outcome, session: String, len: u64 },
}

pub(crate) struct Leaving {
    at_once: bool,
    /// Eine Antwort oder Unteragenten wurden unterbrochen: drüben anstoßen.
    cut: bool,
    since: f64,
    rounds: u32,
    phase: Phase,
    held: Option<Held>,
}

#[derive(Default)]
pub(crate) struct ToServer {
    leaving: std::collections::BTreeMap<String, Leaving>,
    failed: std::collections::BTreeMap<String, (String, f64)>,
}

/// Was das Menü einer Kachel anbietet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Offer {
    /// Kein Server, oder der Chat läuft nicht unter Windows.
    None,
    /// Es gibt noch kein Gespräch, das umziehen könnte.
    Empty,
    Move,
    Cancel,
}

enum Next {
    Stay,
    Gone,
}

impl Deck {
    pub fn server_offer(&self, slot: &str) -> Offer {
        if self.remote.to_server.leaving.contains_key(slot) {
            return Offer::Cancel;
        }
        if self.remote.env.is_none() || self.remote.hub.is_none() || self.wt.env_of(slot) != Env::Windows || self.acc.moves.iter().any(|m| m.slot == slot) {
            return Offer::None;
        }
        if self.session_to_resume(slot).is_some() { Offer::Move } else { Offer::Empty }
    }

    pub fn move_to_server(&mut self, slot: &str, at_once: bool, now: f64) {
        if self.server_offer(slot) != Offer::Move || !self.wt.alive_slots().contains_key(slot) {
            return;
        }
        let st = self.states.get(slot);
        let status = st.and_then(|s| text(s.get("status"))).map_or(Status::None, to_status);
        let busy = MoveWait::of(status).is_some();
        let cut = at_once && (busy || quiet_tile::subagents(st, now) > 0);
        if at_once && busy {
            self.wt.key(slot, "esc", 1);
        }
        note(format!("Agent {slot}: zieht auf den Server um, {}", if at_once { "sofort" } else { "sobald er fertig ist" }));
        self.remote.to_server.failed.remove(slot);
        self.remote.to_server.leaving.insert(slot.into(), Leaving { at_once, cut, since: now, rounds: 0, phase: Phase::Waiting, held: None });
        if let Some(h) = &self.remote.hub {
            h.peek();
        }
    }

    pub fn stay_on_laptop(&mut self, slot: &str) {
        if let Some(mut l) = self.remote.to_server.leaving.remove(slot) {
            self.release_crew(&mut l.held);
            note(format!("Agent {slot}: Umzug auf den Server abgebrochen"));
        }
    }

    /// Kopiert das Deck gerade für diesen Slot? Dann startet ihn nichts anderes neu.
    pub(crate) fn packing(&self, slot: &str) -> bool {
        self.remote.to_server.leaving.get(slot).is_some_and(|l| matches!(l.phase, Phase::Packing { .. }))
    }

    /// Je Takt, vor den Umzügen zwischen Konten.
    pub(crate) fn drive_to_server(&mut self, view: &DeckView, now: f64) {
        self.drive_crew(now);
        self.remote.to_server.failed.retain(|_, (_, until)| now < *until);
        if self.remote.to_server.leaving.is_empty() || self.session_ending() {
            return;
        }
        for (slot, mut l) in std::mem::take(&mut self.remote.to_server.leaving) {
            let status = view.blocks.iter().flat_map(|b| &b.tiles).find(|t| t.slot == slot).map(|t| t.status);
            let Some(status) = status.filter(|_| !self.wt.is_closing(&slot) && self.wt.env_of(&slot) == Env::Windows) else {
                self.release_crew(&mut l.held);
                continue;
            };
            match self.advance(&slot, &mut l, status, now) {
                Ok(Next::Stay) => {
                    self.remote.to_server.leaving.insert(slot, l);
                }
                Ok(Next::Gone) => {}
                Err(why) => {
                    self.release_crew(&mut l.held);
                    note(format!("Agent {slot}: Umzug auf den Server gescheitert, er läuft hier weiter ({why})"));
                    let l = |de, en| self.lang.l(de, en).to_string();
                    let label = match why.as_str() {
                        OFFLINE => l("Umzug: Server getrennt", "Move: server offline"),
                        NO_ACCOUNT => l("Umzug: kein Konto dort", "Move: no account there"),
                        _ => l("Umzug gescheitert", "Move failed"),
                    };
                    self.remote.to_server.failed.insert(slot, (label, now + FAILED_S));
                }
            }
        }
    }

    fn advance(&mut self, slot: &str, l: &mut Leaving, status: Status, now: f64) -> Result<Next, String> {
        let Some(hub) = self.remote.hub.clone() else { return Err("REMOTE_NOT_CONFIGURED".into()) };
        if self.acc.moves.iter().any(|m| m.slot == slot) || self.held_for_resume().iter().any(|h| h == slot) {
            return Ok(Next::Stay);
        }
        let workers = self.workers_of(slot, now);
        let quiet = MoveWait::of(status).is_none() && quiet_tile::subagents(self.states.get(slot), now) == 0;
        // Wer nur auf ein Konto oder einen Platz wartet, wird in der Zeit nicht fertig.
        let patient = now - l.since < PATIENCE_S && l.held.is_none() && workers.iter().any(|w| matches!(w.phase, Stage::Starting | Stage::Running));
        let ready = if l.at_once { now - l.since >= AFTER_ESC_S } else { quiet && !patient };
        if !ready {
            // Der Chat antwortet und wartet dabei vielleicht gerade auf sie.
            self.release_crew(&mut l.held);
        }
        let ready = ready && self.hold_crew(slot, &mut l.held, &workers, l.at_once, now);
        if let Phase::Packing { done, session, len } = &l.phase {
            hub.peek();
            let Some(result) = done.lock().unwrap_or_else(|e| e.into_inner()).take() else { return Ok(Next::Stay) };
            let same = self.log_of(slot).is_some_and(|(sid, p)| sid == *session && p.metadata().is_ok_and(|m| m.len() == *len));
            let (session, landed) = (session.clone(), result?);
            l.phase = Phase::Waiting;
            if ready && same {
                self.switch_to_server(slot, &session, &landed, l.cut, now)?;
                self.hand_over_crew(slot, &mut l.held, &landed.crew, now);
                return Ok(Next::Gone);
            }
            l.rounds += 1;
            return if l.at_once && l.rounds >= ROUNDS { Err("REMOTE_MOVE_NEVER_QUIET".into()) } else { Ok(Next::Stay) };
        }
        if !ready {
            return Ok(Next::Stay);
        }
        let st = hub.status();
        if st.link != LinkState::Up || st.logins.is_empty() {
            hub.peek();
            return if l.at_once && now - l.since > LINK_WAIT_S { Err(OFFLINE.into()) } else { Ok(Next::Stay) };
        }
        self.server_account(slot, now)?;
        if self.background_holds(slot, now) {
            return Ok(Next::Stay);
        }
        let (Some((session, transcript)), Some(r)) = (self.log_of(slot), self.remote.env.as_ref().and_then(AgentEnv::remote)) else { return Err("REMOTE_MOVE_LOG_UNREADABLE".into()) };
        let len = transcript.metadata().map_err(|e| format!("REMOTE_MOVE_LOG_UNREADABLE: {:?}", e.kind()))?.len();
        let shell = self.wt.shell_of(slot).map(|(pid, created)| Shell { pid, created });
        let start = self.start_dir_of(slot, shell).or_else(|| self.wt.folder(&Deck::letter(slot))).unwrap_or_default();
        let mut dirs = slot_dirs(slot, &self.states, &self.live, &self.worktrees);
        dirs.extend(chat_worktree(slot, &self.states, &self.detected_refs));
        let local_root = self.repos_root.clone().unwrap_or_else(deck_core::paths::home_dir).to_string_lossy().into_owned();
        let (crew, workers) = self.pack_crew(&workers);
        let chat = Chat { session: session.clone(), transcript, start, dirs, local_root, repos_root: r.repos_root.clone(), workers, crew };
        let done = Outcome::default();
        l.phase = Phase::Packing { done: done.clone(), session, len };
        std::thread::spawn(move || {
            let r = send(&hub, &chat);
            *done.lock().unwrap_or_else(|e| e.into_inner()) = Some(r);
        });
        Ok(Next::Stay)
    }

    /// Session und Gespräch, mit dem der Chat hier weitermachen würde.
    fn log_of(&self, slot: &str) -> Option<(String, PathBuf)> {
        let sid = self.session_to_resume(slot)?;
        let st = self.states.get(slot);
        let field = |k: &str| st.and_then(|s| text(s.get(k)));
        let reported = field("transcript").map(PathBuf::from).filter(|p| p.file_stem().is_some_and(|s| *s == *sid) && p.is_file());
        let path = reported.or_else(|| transcript_path(&self.paths.projects_dir, &sid, field("cwd")))?;
        Some((sid, path))
    }

    /// Unter welchem Konto er drüben weiterläuft: seinem, wenn es dort angemeldet ist.
    fn server_account(&self, slot: &str, now: f64) -> Result<(String, String), String> {
        let list = self.account_list();
        let from = self.running_account(slot, &list);
        let to = self.server_start(&from, &list, now);
        let there = self.remote.hub.as_ref().and_then(|h| h.status().login(&to));
        if there == Some(LoginState::SignedIn) { Ok((from, to)) } else { Err(NO_ACCOUNT.into()) }
    }

    fn switch_to_server(&mut self, slot: &str, session: &str, landed: &Landed, cut: bool, now: f64) -> Result<(), String> {
        let (from, to) = self.server_account(slot, now)?;
        let list = self.account_list();
        let cwd = self.remote.env.as_ref().and_then(AgentEnv::remote).map(|r| r.to_windows(&landed.cwd)).ok_or("REMOTE_NOT_CONFIGURED")?;
        let _ = std::fs::create_dir_all(&cwd);
        let running = self.running_state(slot);
        let flag = |k: &str| running.as_ref().and_then(|s| text(s.get(k))).map(String::from);
        let mode = self.states.get(slot).and_then(|s| text(s.get("mode"))).map(String::from);
        let args = self.resume_flags(session, flag("model").as_deref(), flag("effort").as_deref(), mode.as_deref());
        let account = self.launch_account_in(Env::Remote, &to, &list);
        let (win, prompt) = (Deck::letter(slot), match (cut, landed.crew.is_empty()) {
            (true, _) => Some(after_server_prompt(self.lang)),
            (_, false) => Some(after_crew_prompt(self.lang)),
            _ => None,
        });
        let screen = self.wt.screen_rows(&win);
        self.wt.set_env(slot, Env::Remote);
        if !self.wt.restart_agent(slot, Some(&cwd), &args, prompt, account.as_ref(), &from) {
            self.wt.set_env(slot, Env::Windows);
            return Err("Fenster nicht bereit".into());
        }
        // Ab jetzt gilt, was der Server meldet.
        let state = std::fs::read(state_path(&self.paths.state_dir, slot)).unwrap_or_default();
        clear_state(&self.paths.state_dir, slot);
        self.note_started_in(slot, Some(&cwd), &win);
        let before = self.store.slot_accounts.get(slot).cloned();
        self.store.set_slot_account(slot, after_move(before.as_ref(), &to));
        self.acc.sessions.insert(slot.into(), session.into());
        self.note_server_move(slot, &to, Some(session.into()), now);
        self.acc.moves.push(Move { slot: slot.into(), from, to: to.clone(), since: now, tries: 1, cwd: Some(cwd), args, prompt, before, screen, model: None, from_laptop: Some(state) });
        let label = &accounts::resolve(&list, &to).label;
        note(format!("Agent {slot}: geht auf dem Server weiter ({}, {label})", landed.cwd));
        for s in &landed.stay {
            note(format!("Agent {slot}: Arbeiter {} bleibt auf dem Laptop: {}", s.name, s.problem));
        }
        for p in landed.placed.iter().filter(|p| !p.problem.is_empty()) {
            note(format!("Agent {slot}: Umzug von {}: {} {}", p.from, p.to, p.problem));
        }
        Ok(())
    }

    /// Das alte Fenster ließ sich nicht beenden: der Chat läuft hier weiter.
    pub(crate) fn back_on_laptop(&mut self, slot: &str, state: &[u8]) {
        if let Some(h) = &self.remote.hub {
            h.close(slot);
        }
        self.crew_stays(slot);
        self.wt.set_env(slot, Env::Windows);
        if !state.is_empty()
            && let Err(e) = atomic_write(&state_path(&self.paths.state_dir, slot), state)
        {
            note(format!("Agent {slot}: Stand nach dem Umzug nicht zurückgeschrieben ({:?})", e.kind()));
        }
    }

    /// Zuletzt über die fertige Ansicht: die Kachel sagt, dass der Umzug aussteht oder läuft.
    pub(crate) fn mark_leaving(&self, view: &mut DeckView) {
        let t = &self.remote.to_server;
        let window_opens = |slot: &str| self.acc.moves.iter().any(|m| m.slot == slot && m.from_laptop.is_some());
        if t.leaving.is_empty() && t.failed.is_empty() && self.acc.moves.is_empty() {
            return;
        }
        for tile in view.blocks.iter_mut().flat_map(|b| b.tiles.iter_mut()) {
            let on_the_way = || self.lang.l("zieht auf den Server", "moving to server").to_string();
            let label = match t.leaving.get(&tile.slot) {
                Some(Leaving { phase: Phase::Packing { .. }, .. }) => on_the_way(),
                None if window_opens(&tile.slot) => on_the_way(),
                Some(_) => self.lang.l("Umzug wartet", "move waiting").to_string(),
                None => match t.failed.get(&tile.slot) {
                    Some((l, _)) => l.clone(),
                    None => continue,
                },
            };
            tile.status_label = label;
        }
    }
}
