//! Die Konten der Agenten auf dem Server. Angemeldet wird dort, nicht hier: ob ein Konto
//! als Ziel taugt, sagt für sie der Anmeldestand des Servers (`Hub::status`), und unter
//! welchem ein Agent wirklich läuft, meldet er selbst (`Hub::runs_as`). Wohin sie ziehen,
//! rechnet `deck_core::remote::choice`; den Umzug macht `account_moves.rs` wie lokal.

use std::collections::HashMap;

use deck_core::account_choice::Choice;
use deck_core::account_rules::{AgentAccount, agent_account, fresh, move_undone, with_pin};
use deck_core::accounts::{self, Account, MAIN, SlotAccount};
use deck_core::accounts_view::AccountsInput;
use deck_core::claude::summary_cache::summary_dir;
use deck_core::field::text;
use deck_core::remote::accounts::{LoginState, ServerAccount};
use deck_core::remote::choice::{follows, starts};
use deck_core::restore::Env;
use deck_core::wt_spec::LaunchAccount;
use deck_services::remote::hub::{LinkState, Status};

use crate::applog::note;
use crate::deck::Deck;

/// Einmal gesetzt: die Festlegungen aus der Zeit, als es auf dem Server nur ein Konto gab,
/// sind gelöst.
const FREED: &str = "server_accounts";
/// So lange (s) bei stehender Verbindung darf der Server einen Umzug noch nicht melden.
const CONFIRM_S: f64 = 90.0;
/// So lange (s) kein neuer Versuch, wenn er ausblieb: jeder öffnet den Chat neu.
pub(crate) const RETRY_UNCONFIRMED_S: f64 = 600.0;

/// Ein Umzug, den der Server noch nicht bestätigt hat. Bis dahin meldet er das alte Konto.
#[derive(Debug, Clone)]
pub struct Unconfirmed {
    to: String,
    session: Option<String>,
    since: f64,
    /// Der Server ist umgezogen; es fehlt nur noch, wie das Gespräch dort jetzt heißt.
    moved: bool,
}

impl Deck {
    pub(crate) fn on_server(&self, slot: &str) -> bool {
        self.wt.env_of(slot) == Env::Remote
    }

    fn server_status(&self) -> Status {
        self.remote.hub.as_ref().map(|h| h.status()).unwrap_or_default()
    }

    /// Läuft und Ziel des Agenten im Slot; `default` = das Standardkonto des Decks.
    pub(crate) fn agent_of(&self, slot: &str, default: &str, list: &[Account]) -> AgentAccount {
        agent_account(self.store.slot_accounts.get(slot), self.acc.on_server.get(slot).map_or(default, String::as_str), list)
    }

    /// Ist das Konto dort angemeldet, wo der Agent läuft? Das Hauptkonto lokal immer: es ist
    /// die Einrichtung des Rechners selbst, auch mit einem API-Schlüssel.
    pub(crate) fn usable_for(&self, slot: &str, id: &str) -> bool {
        if self.on_server(slot) {
            return self.server_status().login(id) == Some(LoginState::SignedIn);
        }
        id == MAIN || self.acc.status.get(id).is_some_and(|s| s.signed_in)
    }

    /// Darf ein Umzug jetzt beginnen? Ohne Verbindung ist der Stand des Agenten alt: er
    /// arbeitet dort vielleicht längst wieder.
    pub(crate) fn reachable(&self, slot: &str) -> bool {
        !self.on_server(slot) || self.server_status().link == LinkState::Up
    }

    /// Warum ein Konto für diesen Server-Agenten kein Ziel ist.
    pub(crate) fn must_be_signed_in_there(&self, a: &Account) -> Result<(), String> {
        let l = |de: String, en: String| Err(if self.lang.is_english() { en } else { de });
        match self.server_status().login(&a.id) {
            Some(LoginState::SignedIn) => Ok(()),
            None => l("Der Server hat den Stand seiner Anmeldungen noch nicht gemeldet.".into(), "The server has not reported its sign-ins yet.".into()),
            Some(_) => l(
                format!("{} ist auf dem Server nicht angemeldet. Anmelden geht in den Einstellungen unter „Server“.", a.label),
                format!("{} is not signed in on the server. Sign in under “Server” in the settings.", a.label),
            ),
        }
    }

    /// Die Kontenliste für den Server. Mit nur einem Konto gilt, wer dort schon angemeldet
    /// ist, auch wenn es ein anderes Konto ist als hier (`ServerAccount::only`).
    pub(crate) fn tell_server_accounts(&self) {
        let Some(hub) = &self.remote.hub else { return };
        let list = self.account_list();
        let several = accounts::several(&list);
        if several && !list.iter().all(|a| self.acc.status.contains_key(&a.id)) {
            return;
        }
        let of = |a: &Account| {
            let st = self.acc.status.get(&a.id);
            let mail = st.filter(|_| several).and_then(|s| s.mail.clone());
            ServerAccount { id: a.id.clone(), label: a.label.clone(), owner: st.and_then(|s| s.owner.clone()), mail, only: !several }
        };
        hub.set_accounts(list.iter().map(of).collect());
    }

    fn server_choices<T>(&self, list: &[Account], now: f64, f: impl FnOnce(&[Choice]) -> T) -> T {
        let (default, info, in_flight, st) = (self.default_account(list), self.account_info(list, now), HashMap::new(), self.server_status());
        let input = AccountsInput { accounts: list, default: &default, slots: &self.store.slot_accounts, info: &info, in_flight: &in_flight, on_server: &self.acc.on_server };
        let there: Vec<Choice> = list.iter().map(|a| Choice { id: &a.id, signed_in: st.login(&a.id) == Some(LoginState::SignedIn), standing: input.standing(&a.id, now) }).collect();
        f(&there)
    }

    /// Unter welchem Konto auf dem Server startet, wer unter `wanted` laufen soll.
    pub(crate) fn server_start(&self, wanted: &str, list: &[Account], now: f64) -> String {
        // Stand unbekannt (gerade erst verbunden): der Server fragt im Fenster selbst.
        if self.server_status().logins.is_empty() {
            return wanted.to_string();
        }
        self.server_choices(list, now, |c| starts(wanted, c).to_string())
    }

    /// Das Konto für einen Start in `env`, wie [`Deck::launch_account`]. Für den Server zählt
    /// nur die Id, die Ordner dort legt er selbst an.
    pub(crate) fn launch_account_in(&self, env: Env, id: &str, list: &[Account]) -> Option<LaunchAccount> {
        if env != Env::Remote {
            return self.launch_account(id, list);
        }
        let a = accounts::resolve(list, id);
        Some(LaunchAccount { id: a.id.clone(), config_dir: None, label: Some(a.label.clone()) })
    }

    /// Für eine neue Session in `env`: das Konto, was das Fenster davon braucht, und der
    /// Eintrag des Slots.
    pub(crate) fn account_for_new(&self, env: Env, now: f64) -> (String, Option<LaunchAccount>, Option<SlotAccount>) {
        let list = self.account_list();
        let id = if env == Env::Remote { self.server_start(&self.default_account(&list), &list, now) } else { self.start_account(&list) };
        let entry = if env == Env::Wsl { self.wsl_account() } else { fresh(&id) };
        let launch = self.launch_account_in(env, &id, &list);
        (id, launch, entry)
    }

    /// Der Eintrag eines Chats, der unter `running` neu aufgeht: auf dem Server kann das ein
    /// anderes Konto sein als zuletzt.
    pub(crate) fn entry_after_start(&self, env: Env, entry: Option<&SlotAccount>, running: &str) -> Option<SlotAccount> {
        if env == Env::Remote { move_undone(entry, running) } else { entry.cloned() }
    }

    /// Je Takt: wem die Server-Agenten folgen, und unter welchem Konto sie dort laufen.
    pub(crate) fn follow_server(&mut self, list: &[Account], now: f64) {
        self.free_server_agents();
        let slots: Vec<String> = self.wt.alive_slots().into_keys().filter(|s| self.on_server(s) && !self.wt.is_closing(s)).collect();
        // Zwischen altem und neuem Fenster lebt keins: der Umzug wartet trotzdem weiter.
        let mut coming = self.held_for_resume();
        coming.extend(self.acc.moves.iter().map(|m| m.slot.clone()));
        // Seine Frist beginnt erst mit dem Fenster: das kommt manchmal erst beim zweiten Versuch.
        for (_, u) in self.acc.unconfirmed.iter_mut().filter(|(s, _)| self.acc.moves.iter().any(|m| m.slot == **s)) {
            u.since = now;
        }
        self.acc.unconfirmed.retain(|s, u| slots.contains(s) || coming.contains(s) || now - u.since < CONFIRM_S);
        // Ebenso bleibt sein Ziel stehen: sonst gälte für ihn kurz das Standardkonto des Decks.
        self.acc.on_server.retain(|s, _| slots.contains(s) || coming.contains(s));
        if slots.is_empty() {
            return;
        }
        let Some(hub) = self.remote.hub.clone() else { return };
        let (st, default) = (self.server_status(), self.default_account(list));
        let up = st.link == LinkState::Up;
        let mut on_server = self.acc.on_server.clone();
        for slot in slots {
            let reported = hub.runs_as(&slot).filter(|_| up);
            self.adopt(&slot, reported.as_ref(), up, now);
            let running = self.running_account(&slot, list);
            // Läuft er unter einem Konto, das der Laptop nicht führt, bleibt er dort, bis der
            // Nutzer etwas anderes wählt.
            let stays = st.logins.is_empty() || reported == Some(None);
            let to = if stays { running } else { self.server_choices(list, now, |c| follows(&default, &running, c).to_string()) };
            on_server.insert(slot, to);
        }
        self.acc.on_server = on_server;
    }

    fn adopt(&mut self, slot: &str, reported: Option<&Option<String>>, up: bool, now: f64) {
        if self.acc.moves.iter().any(|m| m.slot == slot) {
            return;
        }
        if let Some(u) = self.acc.unconfirmed.get_mut(slot) {
            let done = u.moved || reported.is_some_and(|r| r.as_deref() == Some(u.to.as_str()));
            if !up {
                u.since = now;
            }
            if done && !u.moved {
                (u.moved, u.since) = (true, now);
            }
            let (waits, before) = (now - u.since < CONFIRM_S, u.session.clone());
            if !done && waits {
                return;
            }
            self.forget_renewal(slot);
            if !waits || self.keep_summary(slot, before) {
                self.acc.unconfirmed.remove(slot);
            }
            if !done {
                self.acc.retry_after.insert(slot.to_string(), now + RETRY_UNCONFIRMED_S);
                note(format!("Agent {slot}: REMOTE_MOVE_UNCONFIRMED, der Server meldet weiter das alte Konto"));
            }
        }
        let Some(Some(id)) = reported else { return };
        let entry = self.store.slot_accounts.get(slot);
        if entry.map_or(MAIN, |e| e.account.as_str()) != id {
            let next = move_undone(entry, id);
            note(format!("Agent {slot}: läuft auf dem Server unter Konto {id}"));
            self.store.set_slot_account(slot, next);
        }
    }

    /// Ein Umzug auf dem Server beginnt: bis er ihn bestätigt, zählt sein alter Stand nicht.
    pub(crate) fn note_server_move(&mut self, slot: &str, to: &str, session: Option<String>, now: f64) {
        self.acc.unconfirmed.insert(slot.to_string(), Unconfirmed { to: to.to_string(), session, since: now, moved: false });
    }

    /// Der Umzug ist fertig oder aufgegeben. Sonst bekäme ein späterer Agent in diesem Slot
    /// die alte Sitzung.
    pub(crate) fn forget_renewal(&self, slot: &str) {
        if let Some(h) = &self.remote.hub {
            h.cancel_renew(slot);
        }
    }

    /// Setzt der Server als Kopie fort, gelten Titel und Lagebild weiter (wie
    /// `Deck::copy_for_target`), sonst fragte das Deck claude für die Kopie neu. `false` =
    /// noch meldet der Agent das alte Gespräch.
    fn keep_summary(&self, slot: &str, before: Option<String>) -> bool {
        let after = self.states.get(slot).and_then(|s| text(s.get("session_id")));
        let (Some(old), Some(new)) = (before, after) else { return true };
        let of = |sid: &str| summary_dir(&self.paths.state_dir).join(format!("{sid}.json"));
        if old != new && deck_core::agent_flags::valid_session(new) && !of(new).exists() {
            let _ = std::fs::copy(of(&old), of(new));
        }
        old != new
    }

    /// Bis zu dieser Fassung lief auf dem Server alles fest unter dem Hauptkonto. Diese
    /// Festlegungen hat das Deck gesetzt, nicht der Nutzer: einmal lösen, auch die der
    /// geschlossenen Chats. `true` = in diesem Lauf geschehen.
    pub(crate) fn free_server_agents(&mut self) -> bool {
        if self.store.settings.contains_key(FREED) {
            return self.acc.freed;
        }
        self.acc.freed = true;
        let pinned = with_pin(None, Some(MAIN));
        let slots: Vec<String> = self.store.slot_accounts.iter().filter(|(s, e)| Some(*e) == pinned.as_ref() && self.on_server(s)).map(|(s, _)| s.clone()).collect();
        for slot in &slots {
            self.store.set_slot_account(slot, None);
        }
        self.free_closed_server_chats();
        self.put(FREED, true.into());
        if !slots.is_empty() {
            note(format!("Konten auf dem Server: {} Agenten folgen jetzt dem Standardkonto", slots.len()));
        }
        true
    }
}
