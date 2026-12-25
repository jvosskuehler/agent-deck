//! Was das Menü einer Kachel zum Konto anbietet: festlegen oder dem Standard folgen, und
//! „Jetzt wechseln“ für einen Umzug, der auf das Ende der Antwort wartet.
//!
//! „Jetzt wechseln“ ist eine bewusste Entscheidung gegen die Regel aus
//! `deck_core::account_rules::turn_over`: die laufende Antwort geht verloren (die
//! Oberfläche sagt das), dafür zieht der Agent sofort um. Der Weg ist derselbe wie beim
//! Umzug von selbst (`Deck::start_move`, `WtHost::restart_agent`), es bleibt also alles
//! erhalten, was dort erhalten bleibt.

use std::collections::HashMap;

use deck_core::accounts;
use deck_core::accounts_view::AccountsInput;

use crate::applog::note;
use crate::deck::Deck;

impl Deck {
    /// Einträge des Untermenüs „Konto“ einer Kachel (`AccountsInput::menu`); leer, solange
    /// es nur ein Konto gibt.
    pub fn account_menu(&self, slot: &str) -> Vec<(String, Option<String>, bool)> {
        let list = self.account_list();
        if !accounts::several(&list) || self.wt.env_of(slot) == deck_core::restore::Env::Wsl {
            return Vec::new();
        }
        let (default, info, in_flight) = (self.default_account(&list), HashMap::new(), HashMap::new());
        AccountsInput { accounts: &list, default: &default, slots: &self.store.slot_accounts, info: &info, in_flight: &in_flight, on_server: &self.acc.on_server }.menu(slot, self.lang)
    }

    /// Wartet der Umzug dieses Agenten auf ihn selbst (Antwort, Rückfrage)? Dann bietet
    /// das Menü „Jetzt wechseln“ an. Stand des letzten Takts.
    pub fn can_move_now(&self, slot: &str) -> bool {
        self.acc.waits.reason(slot).is_some_and(|w| w.forcible())
    }

    /// „Jetzt wechseln“: den fälligen Umzug sofort beginnen, auch mitten in einer Antwort.
    /// Abgelehnt, wenn kein Umzug ansteht, schon einer läuft oder das Ziel nicht
    /// angemeldet ist.
    pub fn move_agent_now(&mut self, slot: &str, now: f64) -> Result<(), String> {
        self.only_windows()?;
        let english = self.lang.is_english();
        let refuse = |de: String, en: String| Err(if english { en } else { de });
        if !self.wt.alive_slots().contains_key(slot) {
            return refuse(format!("Agent {slot} ist nicht offen."), format!("Agent {slot} is not open."));
        }
        let list = self.account_list();
        let a = self.agent_of(slot, &self.default_account(&list), &list);
        if !a.moving() {
            return refuse(format!("Agent {slot} läuft schon unter seinem Konto."), format!("Agent {slot} already runs under its account."));
        }
        if self.acc.moves.iter().any(|m| m.slot == slot) || self.held_for_resume().iter().any(|h| h == slot) {
            return refuse(format!("Agent {slot} wechselt gerade."), format!("Agent {slot} is switching right now."));
        }
        let (_, target) = self.known(&a.target)?;
        self.must_be_usable_for(slot, &list, &target)?;
        if !self.reachable(slot) {
            return refuse("Der Server ist gerade nicht erreichbar. Der Agent wechselt, sobald er wieder da ist.".into(), "The server cannot be reached right now. The agent switches once it is back.".into());
        }
        note(format!("Agent {slot}: Umzug auf {} ({}) von Hand sofort, die laufende Antwort geht verloren", target.label, target.id));
        self.acc.retry_after.remove(slot);
        if self.background_holds(slot, now) {
            self.acc.forced.insert(slot.to_string());
            return Ok(());
        }
        if self.start_move(slot, &a.running, &a.target, &list, now, false) {
            return Ok(());
        }
        refuse(format!("Das Fenster von Agent {slot} ließ sich nicht neu öffnen."), format!("The window of agent {slot} could not be reopened."))
    }
}
