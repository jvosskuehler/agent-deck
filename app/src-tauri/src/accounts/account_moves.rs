//! Einen Agenten auf ein anderes Konto umziehen: sein Fenster geht im selben Slot unter
//! dem Zielkonto neu auf und setzt die Session mit `claude --resume` fort. Wann das sein
//! darf, rechnet `deck_core::account_rules`; das Fenster öffnet `WtHost::restart_agent`.
//!
//! Was dabei erhalten bleibt und warum:
//! * **Der Slot** und damit alles, was an seinem Namen hängt (Ticket, Effort, gezogene
//!   Reihenfolge, `refs.json`, worktree-Marker): der Umzug ruft weder `close_agent` noch
//!   `forget_slot`.
//! * **Die Zustandsdatei** (`Deck::drop_inherited` und `AccountsState::carry`): die neue
//!   Shell ist jünger als die letzte Meldung, die Datei gälte sonst als die des Vorgängers
//!   und würde gelöscht. Nach einem Fortsetzen meldet aber kein Hook die Session neu.
//! * **Der Platz auf dem Bildschirm**: das neue Fenster geht an der Stelle des alten auf,
//!   der Block wird in seiner alten Reihenfolge gelegt, und die Kachel bleibt solange an
//!   ihrem Platz ([`Move::screen`]).
//! * **Kein Absturz**: der Tod der alten Shell gilt als vom Deck gewollt
//!   (`wt_restart.rs`), `crash_resume` fasst den Slot nicht an.
//!
//! Ein Agent ohne Gespräch (frisch, nie etwas gefragt) hat nichts fortzusetzen und startet
//! schlicht neu; seine alte Zustandsdatei verfällt dann wie bei jedem neuen Agenten.
//!
//! Wartet ein Umzug, steht der Grund einmal im Protokoll (`deck_core::account_wait`); von
//! Hand geht er auch mitten in einer Antwort (`account_menu.rs`, „Jetzt wechseln“), auf
//! demselben Weg. Scheitert das Fortsetzen (claude endet sofort), steht die Shell unter
//! dem Zielkonto am Prompt, der Eintrag stimmt also; [`Deck::check_landed`] sagt es einmal.

use std::collections::HashMap;

use deck_core::account_rules::{after_cut_prompt, after_helpers_prompt, after_limit_prompt, after_move, model_restart_prompt, move_undone, resumable_session};
use deck_core::account_settle::DUE_REPLY_WAIT_S;
use deck_core::account_wait::{MoveWait, waited_text};
use deck_core::accounts::{self, Account, SlotAccount};
use deck_core::accounts_view::AccountsInput;
use deck_core::agent_flags::flags;
use deck_core::api_stop::{TAIL_BYTES, ended_at_limit, main_turn_over, read_tail};
use deck_core::claude::exit_reason::exit_text;
use deck_core::claude::summary_cache::{summary_dir, transcript_path};
use deck_core::crash_resume::{LAUNCH_WAIT_S, MAX_TRIES};
use deck_core::field::text;
use deck_core::model_limit::Fallback;
use deck_core::prompt_cache::WORKING;
use deck_core::view::DeckView;

use crate::applog::note;
use crate::deck::Deck;
use crate::wt_host::Restart;

/// Ein Umzug, dessen neues Fenster sich noch nicht gemeldet hat.
#[derive(Debug, Clone)]
pub struct Move {
    pub slot: String,
    pub from: String,
    /// Zielkonto; der Eintrag in `slot_account.json` nennt es schon.
    pub to: String,
    /// Wann zuletzt gestartet (Unix-Sekunden).
    pub(crate) since: f64,
    pub(crate) tries: u32,
    pub(crate) cwd: Option<String>,
    pub(crate) args: String,
    /// Anstoß zum Weitermachen: die letzte Antwort endete am Limit, oder der Umzug beendet
    /// Unteragenten.
    pub(crate) prompt: Option<&'static str>,
    /// Der Eintrag vor dem Umzug: gilt wieder, wenn die alte Shell sich nicht beenden ließ.
    pub(crate) before: Option<SlotAccount>,
    /// Lage der Fenster des Blocks beim Start: so bleibt die Kachel an ihrem Platz, bis
    /// das neue Fenster da ist.
    pub screen: (Vec<Vec<String>>, u32),
    /// Weicht er dabei auf ein anderes Modell aus (`model_fallback.rs`): sein Name für die Kachel.
    pub model: Option<String>,
    /// Er zieht vom Laptop auf den Server (`to_server.rs`): sein Stand hier. Scheitert es,
    /// läuft er damit hier weiter.
    pub from_laptop: Option<Vec<u8>>,
}

/// Ein Umzug, dessen neue Shell lebt: gleich wird nachgesehen, ob claude darin läuft.
#[derive(Debug, Clone)]
pub struct Landed {
    pub slot: String,
    to: String,
    at: f64,
}

/// Ließ sich ein Agent nicht beenden, so lange (s) kein neuer Versuch.
const RETRY_FAILED_S: f64 = 60.0;
/// So lange (s) nach dem Start der neuen Shell hat ein claude, das nicht fortsetzen kann,
/// längst aufgegeben; eines, das läuft, steht dann als Kindprozess da.
pub const LANDED_CHECK_S: f64 = 8.0;

fn short(sid: &str) -> &str {
    sid.get(..8).unwrap_or(sid)
}

impl Deck {
    /// Je Takt, nach dem Bauen der Ansicht (sie sagt, wessen Antwort zu Ende ist):
    /// höchstens einen neuen Umzug beginnen. Jeder kostet einen Vorhang und einen Start von
    /// Claude Code.
    pub fn drive_moves(&mut self, view: &DeckView, now: f64) {
        // Beim Herunterfahren schließt Windows die Fenster; ein Umzug öffnete eins neu.
        if !self.accounts_enabled() || self.session_ending() {
            return;
        }
        let list = self.account_list();
        if !accounts::several(&list) {
            return;
        }
        let default = self.default_account(&list);
        let held = self.held_for_resume();
        let due = self.due_accounts(&list, now);
        let shown = &self.shown_slots;
        self.acc.waits.keep(|slot| shown.iter().any(|s| s == slot));
        self.acc.settle.keep(|slot| shown.iter().any(|s| s == slot));
        self.acc.helpers.keep(|slot| shown.iter().any(|s| s == slot));
        self.acc.reply.keep(|slot| shown.iter().any(|s| s == slot));
        for tile in view.blocks.iter().flat_map(|b| b.tiles.iter()) {
            let slot = tile.slot.as_str();
            // Beim Schließen ist der Eintrag des Slots schon vergessen, die Kachel aber noch
            // einen Takt da: ohne das zöge der Agent „vom Hauptkonto“ um und käme zurück.
            if self.wt.is_closing(slot) {
                continue;
            }
            let a = self.agent_of(slot, &default, &list);
            if !a.moving() {
                self.acc.settle.forget(slot);
                self.acc.helpers.forget(slot);
                self.acc.reply.forget(slot);
                self.acc.blocked.remove(slot);
                self.acc.retry_after.remove(slot);
                self.acc.waits.clear(slot, now);
                self.acc.forced.remove(slot);
                continue;
            }
            let busy = self.packing(slot) || self.acc.moves.iter().any(|m| m.slot == slot) || held.iter().any(|h| h == slot);
            let paused = self.acc.retry_after.get(slot).is_some_and(|t| now < *t);
            // Auch während er wartet: hielt das Ziel so lange, ist die Frist dann schon um.
            let settled = self.acc.settle.settled(slot, &a.target, now);
            if busy || paused || self.acc.gaps.open(slot) || !self.reachable(slot) {
                continue;
            }
            let signed_out = !self.usable_for(slot, &a.target);
            let resting = self.acc.resting.contains(slot);
            let why = resting.then_some(MoveWait::Resting).or_else(|| signed_out.then_some(MoveWait::SignedOut)).or_else(|| MoveWait::of(tile.status));
            // Auf einem fälligen Konto halten Unteragenten und Meldungen den Chat nicht fest,
            // die Hauptantwort höchstens `DUE_REPLY_WAIT_S`.
            let on_due = why == Some(MoveWait::Working) && (due.contains(&a.running) || self.model_due_here(slot, &a.running, &list, now));
            let stuck = on_due && self.held_on_due_account(slot);
            if !stuck {
                self.acc.helpers.forget(slot);
            }
            if !on_due || stuck {
                self.acc.reply.forget(slot);
            }
            let helpers_go = stuck && self.acc.helpers.settled(slot, &a.target, now);
            let cut = on_due && !stuck && self.acc.reply.held_for(slot, &a.target, now, DUE_REPLY_WAIT_S);
            let forced = self.acc.forced.contains(slot);
            let why = why.filter(|w| !(helpers_go || cut || forced && w.forcible()));
            if let Some(why) = why {
                if self.acc.waits.note(slot, why, now) {
                    note(why.line(slot, &accounts::resolve(&list, &a.target).label, &a.target));
                }
                continue;
            }
            if !(settled || forced) || self.background_holds(slot, now) {
                continue;
            }
            if self.start_move(slot, &a.running, &a.target, &list, now, cut) {
                self.acc.forced.remove(slot);
                break;
            }
        }
    }

    /// Die Ids der Konten kurz vor voll (`Standing::due`).
    fn due_accounts(&self, list: &[Account], now: f64) -> Vec<String> {
        let (default, info, in_flight) = (self.default_account(list), self.account_info(list, now), HashMap::new());
        let input = AccountsInput { accounts: list, default: &default, slots: &self.store.slot_accounts, info: &info, in_flight: &in_flight, on_server: &self.acc.on_server };
        input.due_ids(now).into_iter().map(String::from).collect()
    }

    /// Das Ende des Transcripts, das der Agent gemeldet hat.
    pub(crate) fn transcript_tail(&self, slot: &str) -> Option<String> {
        let path = text(self.states.get(slot)?.get("transcript"))?;
        read_tail(std::path::Path::new(path), TAIL_BYTES)
    }

    /// Meldet der Agent nur noch Arbeit, weil ein Unteragent läuft?
    pub(crate) fn only_helpers(&self, slot: &str) -> bool {
        let working = self.states.get(slot).and_then(|s| text(s.get("status"))).is_some_and(|s| WORKING.contains(&s));
        working && self.transcript_tail(slot).is_some_and(|t| main_turn_over(&t))
    }

    /// Meldet der Agent Arbeit, obwohl die Hauptantwort zu Ende ist (nur noch Unteragenten)
    /// oder am Limit stand und danach nur Meldungen von Hintergrundaufträgen kamen?
    pub(crate) fn held_on_due_account(&self, slot: &str) -> bool {
        let working = self.states.get(slot).and_then(|s| text(s.get("status"))).is_some_and(|s| WORKING.contains(&s));
        working && self.transcript_tail(slot).is_some_and(|t| main_turn_over(&t) || ended_at_limit(&t))
    }

    /// Ein Hindernis je Slot einmal protokollieren, nicht in jedem Takt.
    fn block_once(&mut self, slot: &str, line: String) {
        if self.acc.blocked.insert(slot.to_string()) {
            note(line);
        }
    }

    /// Den Umzug beginnen. `cut` = er unterbricht eine laufende Antwort auf einem fälligen
    /// Konto, der Agent bekommt einen Anstoß. `false` = nicht gestartet (steht einmal im Protokoll).
    pub(crate) fn start_move(&mut self, slot: &str, from: &str, to: &str, list: &[Account], now: f64, cut: bool) -> bool {
        let fallback = self.fallback_on(slot, to, list, now);
        self.start_move_as(slot, from, to, list, now, cut, fallback)
    }

    /// Die Session, mit der `slot` nach einem Neustart weitermacht.
    pub(crate) fn session_to_resume(&self, slot: &str) -> Option<String> {
        let has_content = |path: &str| std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() > 0);
        resumable_session(self.states.get(slot), has_content).or_else(|| self.acc.sessions.get(slot).cloned())
    }

    /// Wie [`Deck::start_move`], mit dem Modell, mit dem er fortsetzt (`model_fallback.rs`);
    /// `from == to` = Neustart am selben Konto, nur wegen des Modells.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn start_move_as(&mut self, slot: &str, from: &str, to: &str, list: &[Account], now: f64, cut: bool, fallback: Option<Fallback>) -> bool {
        let st = self.states.get(slot);
        let session = self.session_to_resume(slot);
        let field = |k: &str| st.and_then(|s| text(s.get(k))).map(String::from);
        let running = self.running_state(slot);
        let flag = |k: &str| running.as_ref().and_then(|s| text(s.get(k))).map(String::from);
        let (model, effort, mode) = (flag("model"), flag("effort"), field("mode"));
        let at_limit = session.is_some() && self.transcript_tail(slot).is_some_and(|t| ended_at_limit(&t));
        let helpers = session.is_some() && !at_limit && self.only_helpers(slot);
        let cut = session.is_some() && cut && !at_limit && !helpers;
        let prompt = match (at_limit, helpers, cut) {
            (true, _, _) | (_, true, _) | (_, _, true) if from == to => Some(model_restart_prompt(at_limit, self.lang)),
            (true, _, _) => Some(after_limit_prompt(self.lang)),
            (_, true, _) => Some(after_helpers_prompt(self.lang)),
            (_, _, true) => Some(after_cut_prompt(self.lang)),
            _ => None,
        };
        let shell = self.wt.shell_of(slot).map(|(pid, created)| deck_core::restore::Shell { pid, created });
        let cwd = self.start_dir_of(slot, shell);
        // Auf dem Server legt er die Kopie selbst an, hier liegt nur der Spiegel.
        let there = self.on_server(slot);
        let copy = session.as_deref().filter(|_| from != to && !there).and_then(|sid| self.copy_for_target(slot, sid, field("transcript").as_deref(), cwd.as_deref(), to, list));
        let session = copy.clone().or(session);
        let fell = fallback.map(|f| f.model);
        let args = match (&session, &fell) {
            (Some(sid), Some(m)) => self.resume_flags_with(sid, m, effort.as_deref(), mode.as_deref()),
            (Some(sid), None) => self.resume_flags(sid, model.as_deref(), effort.as_deref(), mode.as_deref()),
            (None, m) => flags(None, m.clone().or_else(|| self.chosen_model()).as_deref(), self.chosen_effort(), None),
        };
        let account = self.launch_account_in(self.wt.env_of(slot), to, list);
        let server = self.remote.hub.clone().filter(|_| there);
        if let Some(h) = &server {
            h.renew(slot);
        }
        let win = Deck::letter(slot);
        let screen = self.wt.screen_rows(&win);
        if let Some(cwd) = cwd.as_deref().filter(|_| from != to && !there) {
            self.carry_trust(slot, to, cwd, list);
        }
        if !self.wt.restart_agent(slot, cwd.as_deref(), &args, prompt, account.as_ref(), from) {
            self.forget_renewal(slot);
            self.block_once(slot, format!("Agent {slot}: Umzug auf Konto {to} nicht gestartet (Fenster nicht bereit)"));
            return false;
        }
        if there {
            self.note_server_move(slot, to, session.clone().filter(|_| from != to), now);
        }
        self.acc.blocked.remove(slot);
        self.note_started_in(slot, cwd.as_deref(), &win);
        let before = self.store.slot_accounts.get(slot).cloned();
        self.store.set_slot_account(slot, after_move(before.as_ref(), to));
        let model = fell.map(|m| self.acc.model.fell(slot, &m));
        let how = match &session {
            Some(sid) => {
                self.acc.carry.insert(slot.to_string());
                self.acc.sessions.insert(slot.to_string(), sid.clone());
                let nudge = match (at_limit, helpers, cut) {
                    (true, _, _) => ", am Limit stehengeblieben: mit Anstoß",
                    (_, true, _) => ", nur noch Unteragenten liefen, sie werden unterbrochen: mit Anstoß",
                    (_, _, true) => ", Konto fällig und die Antwort lief zu lange, sie wird unterbrochen: mit Anstoß",
                    _ => "",
                };
                let copied = if copy.is_some() { " als eigene Kopie für das Zielkonto" } else { "" };
                format!("Session {} wird{copied} fortgesetzt{nudge}", short(sid))
            }
            None => {
                self.acc.carry.remove(slot);
                self.acc.sessions.remove(slot);
                "noch kein Gespräch, startet frisch".to_string()
            }
        };
        let label = |id: &str| accounts::resolve(list, id).label.clone();
        let waited = waited_text(self.acc.waits.clear(slot, now));
        let with = model.as_ref().map(|m| format!(", weiter mit {m}")).unwrap_or_default();
        if from == to {
            note(format!("Agent {slot}: startet unter {} ({to}) neu, {how}{with}{waited}", label(to)));
        } else {
            note(format!("Agent {slot}: zieht von {} ({from}) auf {} ({to}) um, {how}{with}{waited}", label(from), label(to)));
        }
        self.acc.moves.push(Move { slot: slot.into(), from: from.into(), to: to.into(), since: now, tries: 1, cwd, args, prompt, before, screen, model, from_laptop: None });
        true
    }

    /// Ein Ordner, dem ein Konto vertraut, gilt auch unter dem Zielkonto als vertraut.
    fn carry_trust(&self, slot: &str, to: &str, cwd: &str, list: &[Account]) {
        let (_, own) = self.account_files(accounts::resolve(list, to));
        let all: Vec<std::path::PathBuf> = list.iter().map(|a| self.account_files(a).1).collect();
        let others: Vec<&std::path::Path> = all.iter().map(std::path::PathBuf::as_path).collect();
        if let Err(e) = deck_core::account_files::carry_over(&own, &others, cwd) {
            note(format!("Agent {slot}: Vertrauen in den Ordner nicht auf Konto {to} übernommen ({:?}), claude fragt beim Fortsetzen nach", e.kind()));
        }
    }

    /// Die Session-Id einer Kopie im Besitz des Zielkontos, wenn das Deck sie selbst anlegt
    /// (`deck_core::claude::session_copy`); `None` = die Session selbst fortsetzen.
    pub(crate) fn copy_for_target(&self, slot: &str, sid: &str, transcript: Option<&str>, cwd: Option<&str>, to: &str, list: &[Account]) -> Option<String> {
        let reported = transcript.map(std::path::PathBuf::from).filter(|p| p.file_stem().is_some_and(|s| s == sid) && p.is_file());
        let transcript = reported.or_else(|| transcript_path(&self.paths.projects_dir, sid, cwd))?;
        let (_, claude_json) = self.account_files(accounts::resolve(list, to));
        match deck_services::session_copy::copy_for_account(&transcript, sid, &claude_json) {
            Ok(copy) => copy.map(|c| {
                if c.companion.failed > 0 {
                    let (ok, failed) = (c.companion.files, c.companion.failed);
                    note(format!("Agent {slot}: Begleitordner von Session {} unvollständig kopiert ({ok} Dateien, {failed} Fehler), betroffene Unteragenten lassen sich nicht fortsetzen", short(sid)));
                }
                // Titel und Lagebild gelten weiter, sonst fragte das Deck claude für die Kopie neu.
                let cache = summary_dir(&self.paths.state_dir);
                let _ = std::fs::copy(cache.join(format!("{sid}.json")), cache.join(format!("{}.json", c.session_id)));
                c.session_id
            }),
            Err(e) => {
                note(format!("Agent {slot}: Session {} nicht kopiert ({e}), claude fragt beim Fortsetzen selbst nach dem Konto", short(sid)));
                None
            }
        }
    }

    /// Je Takt, vor dem Bauen der Ansicht. Laufende Umzüge: fertig (neue Shell lebt), gescheitert (alte ließ sich nicht
    /// beenden: der Eintrag gilt wieder wie vorher) oder überfällig (noch ein Versuch wie
    /// beim Fortsetzen nach einem Absturz, dann aufgeben). Jeder Ausgang einmal im Protokoll.
    pub fn settle_moves(&mut self, now: f64) {
        // Endete das vorige Deck, bevor es die alte Shell beendete, nannte der Eintrag schon
        // das Ziel; er läuft aber noch unter dem alten Konto.
        for (slot, from) in self.wt.drain_undone_restarts() {
            let entry = move_undone(self.store.slot_accounts.get(&slot), &from);
            self.store.set_slot_account(&slot, entry);
        }
        self.check_landed(now);
        for mut m in std::mem::take(&mut self.acc.moves) {
            match self.wt.restart_state(&m.slot) {
                Restart::Done => {
                    self.wt.finish_restart(&m.slot);
                    self.acc.landed.push(Landed { slot: m.slot, to: m.to, at: now });
                }
                Restart::Failed => {
                    self.wt.finish_restart(&m.slot);
                    self.acc.carry.remove(&m.slot);
                    self.acc.unconfirmed.remove(&m.slot);
                    if let Some(state) = &m.from_laptop {
                        self.back_on_laptop(&m.slot, state);
                    }
                    self.forget_renewal(&m.slot);
                    self.store.set_slot_account(&m.slot, m.before.clone());
                    self.acc.model.undo_fall(&m.slot);
                    self.acc.retry_after.insert(m.slot.clone(), now + RETRY_FAILED_S);
                    let line = format!("Agent {}: Umzug auf Konto {} gescheitert, er ließ sich nicht beenden und läuft weiter unter {}", m.slot, m.to, m.from);
                    self.block_once(&m.slot, line);
                }
                Restart::Running | Restart::None if now - m.since < LAUNCH_WAIT_S || self.session_ending() => self.acc.moves.push(m),
                Restart::Running | Restart::None if m.tries < MAX_TRIES => {
                    let list = self.account_list();
                    let account = self.launch_account_in(self.wt.env_of(&m.slot), &m.to, &list);
                    let started = self.wt.retry_restart(&m.slot, m.cwd.as_deref(), &m.args, m.prompt, account.as_ref());
                    note(format!("Agent {}: nach dem Umzug kein Fenster, {}", m.slot, if started { "zweiter Versuch" } else { "zweiter Versuch nicht gestartet" }));
                    m.tries += 1;
                    m.since = now;
                    self.acc.moves.push(m);
                }
                Restart::Running | Restart::None => {
                    self.wt.finish_restart(&m.slot);
                    self.acc.carry.remove(&m.slot);
                    self.forget_renewal(&m.slot);
                    self.crew_stays(&m.slot);
                    note(format!("Agent {}: nach dem Umzug auf Konto {} kam auch beim {}. Versuch kein Fenster, aufgegeben", m.slot, m.to, m.tries));
                }
            }
        }
    }

    /// Je Takt: lief das Fortsetzen unter dem Zielkonto an? Ein claude, das nicht fortsetzen
    /// kann (Konto dort nicht zugelassen, Session nicht gefunden), endet sofort und lässt
    /// die Shell am Prompt stehen. Das Deck ändert daran nichts, sagt es aber auf der Kachel.
    pub fn check_landed(&mut self, now: f64) {
        for l in std::mem::take(&mut self.acc.landed) {
            if now - l.at < LANDED_CHECK_S {
                self.acc.landed.push(l);
            } else if !self.on_server(&l.slot) && self.wt.shell_has_child(&l.slot) == Some(false) {
                self.acc.failed_resumes += 1;
                let end = exit_text(&self.paths.state_dir, &l.slot);
                note(format!("Agent {}: nach dem Umzug auf Konto {} läuft in seinem Fenster kein claude, das Fortsetzen ist gescheitert ({end}, der Grund steht im Fenster)", l.slot, l.to));
                self.restore.failed.insert(l.slot, now);
            }
        }
    }

    /// Die Fensterlage eines Blocks, solange einer seiner Agenten umzieht: die vom Beginn
    /// des Umzugs, damit seine Kachel nicht für zwei Sekunden ans Ende springt.
    pub fn screen_during_move(&self, win: &str) -> Option<(Vec<Vec<String>>, u32)> {
        self.acc.moves.iter().find(|m| Deck::letter(&m.slot) == win).map(|m| m.screen.clone())
    }
}
