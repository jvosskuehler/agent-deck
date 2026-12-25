//! Zuletzt geschlossenen Chat wieder öffnen, wie Strg+Shift+T im Browser: die App-Seite
//! von `deck_core::closed_chats`. Geschlossen über die Kachel ([`Deck::close_agent`]) oder
//! einzeln per Fensterkreuz ([`Deck::restore_closed_by_user`]) kommt ein Chat auf den
//! Stapel; die Taste setzt den obersten per `--resume` an seinem alten Platz fort.

use std::collections::HashSet;
use std::path::PathBuf;

use deck_core::account_rules::agent_account;
use deck_core::accounts::MAIN;
use deck_core::closed_chats::{self, ClosedChats};
use deck_core::paths::{load_json, save_json};
use deck_core::restore::Env;

use crate::applog::note;
use crate::deck::Deck;

fn short(sid: &str) -> &str {
    sid.get(..8).unwrap_or(sid)
}

impl Deck {
    fn closed_file(&self) -> PathBuf {
        self.paths.app_dir.join(closed_chats::FILE)
    }

    fn save_closed(&self, stack: &ClosedChats) {
        if let Err(e) = save_json(&self.closed_file(), &stack.to_value()) {
            note(format!("Geschlossene Chats nicht gespeichert ({:?})", e.kind()));
        }
    }

    /// Siehe `Deck::free_server_agents`.
    pub(crate) fn free_closed_server_chats(&self) {
        let mut stack = ClosedChats::load(load_json(&self.closed_file()));
        let mut changed = false;
        for c in stack.chats.iter_mut().filter(|c| c.env == Env::Remote && c.account.is_some()) {
            (c.account, changed) = (None, true);
        }
        if changed {
            self.save_closed(&stack);
        }
    }

    /// Der Nutzer hat `slot` geschlossen: mit Session, Ordner, Konto und Platz aus dem
    /// Abbild auf den Stapel. Vor dem nächsten Abgleich aufrufen, solange er dort noch steht.
    pub(crate) fn remember_closed(&mut self, slot: &str, now: f64) {
        let Some(chat) = self.restore.tracker.snapshot().chat(slot).cloned() else { return };
        let mut stack = ClosedChats::load(load_json(&self.closed_file()));
        if stack.remember(&chat, now) {
            self.save_closed(&stack);
        }
    }

    /// Taste „Zuletzt geschlossenen wieder öffnen“ (`config::REOPEN_CLOSED_HOTKEY`): im
    /// alten Block, sonst wie ＋ im Block des zuletzt benutzten. Eine Session, die schon
    /// wieder offen ist, wird übersprungen.
    pub fn reopen_closed(&mut self, now: f64) {
        // An den lebenden Shells gemessen: das Abbild führt einen eben Geschlossenen bis zum nächsten Takt.
        // Wessen Shell noch einen Moment lebt, weil er gerade zugeht, der ist nicht offen.
        let mut alive = self.wt.alive_slots();
        alive.retain(|slot, _| !self.wt.is_closing(slot));
        let snap = self.restore.tracker.snapshot();
        let open: HashSet<String> = snap
            .chats
            .iter()
            .filter(|c| alive.contains_key(&c.slot))
            .map(|c| c.session_id.clone())
            .chain(self.acc.sessions.iter().filter(|(s, _)| alive.contains_key(*s)).map(|(_, sid)| sid.clone()))
            .collect();
        let mut stack = ClosedChats::load(load_json(&self.closed_file()));
        let before = stack.chats.len();
        let chat = stack.take_latest(|s| open.contains(s), |c| self.wt.has_env(c.env));
        if stack.chats.len() != before {
            self.save_closed(&stack);
        }
        let Some(chat) = chat else {
            note(match stack.chats.len() {
                0 => "Wieder-öffnen-Taste: kein geschlossener Chat gemerkt".to_string(),
                n => format!("Wieder-öffnen-Taste: {n} gemerkte Chats liefen in WSL, es ist keine Distro eingerichtet"),
            });
            return;
        };
        let win = Some(chat.block.clone()).filter(|w| self.wt.has(w)).or_else(|| self.block_here());
        let Some(win) = win else {
            note("Wieder-öffnen-Taste: kein Block offen, nichts gestartet");
            stack.chats.push(chat);
            self.save_closed(&stack);
            return;
        };
        let sid = chat.session_id.clone();
        let args = self.resume_flags(&sid, chat.model.as_deref(), chat.effort.as_deref(), chat.mode.as_deref());
        let accounts = self.account_list();
        let running = agent_account(chat.account.as_ref(), MAIN, &accounts).running;
        let running = if chat.env == Env::Remote { self.server_start(&running, &accounts, now) } else { running };
        let account = self.launch_account_in(chat.env, &running, &accounts);
        let Some(name) = self.wt.reopen_agent(chat.env, &win, &chat.slot, chat.cwd.as_deref(), &args, None, account.as_ref(), false) else {
            note(format!("{}: Wieder öffnen nicht gestartet (Block {win} nicht verbunden oder Flags unbrauchbar)", chat.slot));
            stack.chats.push(chat);
            self.save_closed(&stack);
            return;
        };
        note(format!("{name} wieder geöffnet (Session {}, geschlossen als {})", short(&sid), chat.slot));
        self.forget_account_traces(&name);
        self.note_started_in(&name, chat.cwd.as_deref(), &win);
        self.store.set_slot_account(&name, self.entry_after_start(chat.env, chat.account.as_ref(), &running));
        let steady = self.steady_now(now);
        self.resume_memo.record(&sid, steady);
        // Nach `--resume` meldet kein Hook die Session neu.
        self.acc.sessions.insert(name.clone(), sid);
        self.active_slot = Some(name);
    }
}
