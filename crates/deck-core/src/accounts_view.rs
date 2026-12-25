//! Die Konten fertig für die Oberfläche: Pille und Statustext der Kachel, Kontenliste,
//! Hinweis bei erreichtem Limit, Einträge des Kachelmenüs. Regeln in `account_rules.rs`,
//! `account_choice.rs` und `account_limit.rs`, Typen in `view_accounts.rs`.

use std::collections::{BTreeMap, HashMap};

use crate::account_choice::{Choice, Standing, target, target_with_models};
use crate::account_rules::{AgentAccount, agent_account, turn_over};
use crate::accounts::{Account, MAIN, SlotAccount, index_of, resolve};
use crate::claude::usage::{UsageSnapshot, usage_view};
use crate::claude::usage_live::Live;
use crate::i18n::Lang;
use crate::model_limit::ModelLimits;
use crate::view::Status;
use crate::view_accounts::{AccountNotice, AccountView, TileAccount};

/// Vor einem Wert in `in_flight`: der Agent startet am selben Konto mit diesem Modell neu.
pub const MODEL_RESTART: &str = "model:";

/// Was die App über ein Konto weiß.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AccountInfo {
    pub signed_in: bool,
    /// E-Mail der Anmeldung (aus `.claude.json`).
    pub mail: Option<String>,
    /// Stand des Usage-Pollers dieses Kontos.
    pub usage: Option<UsageSnapshot>,
    /// Auslastung aus der letzten Antwort (`state\usage-live`); der frischere Stand zählt.
    pub live: Option<Live>,
    /// Modelle, an deren Limit ein Chat unter diesem Konto gerade steht (`api_stop::model_limit_hit`).
    pub model_hits: Vec<String>,
}

/// Alles, woraus die Konten-Ansicht entsteht.
pub struct AccountsInput<'a> {
    /// Alle Konten, das Hauptkonto zuerst (`accounts::list`).
    pub accounts: &'a [Account],
    /// Id des Standardkontos.
    pub default: &'a str,
    /// `slot_account.json`.
    pub slots: &'a BTreeMap<String, SlotAccount>,
    pub info: &'a HashMap<String, AccountInfo>,
    /// Slots, deren Fenster gerade unter einem anderen Konto neu aufgeht: Slot → Ziel, bei
    /// einem Neustart wegen des Modells [`MODEL_RESTART`] und der Name des Modells.
    pub in_flight: &'a HashMap<String, String>,
    /// Slots auf dem Server und das Konto, dem sie dort folgen (`remote::choice`).
    pub on_server: &'a BTreeMap<String, String>,
}

impl AccountsInput<'_> {
    pub fn agent(&self, slot: &str) -> AgentAccount {
        let default = self.on_server.get(slot).map_or(self.default, String::as_str);
        agent_account(self.slots.get(slot), default, self.accounts)
    }

    fn label(&self, id: &str) -> String {
        resolve(self.accounts, id).label.clone()
    }

    /// Stand eines Kontos aus Poller und letzter Antwort.
    pub fn standing(&self, id: &str, now: f64) -> Standing {
        let info = self.info.get(id);
        Standing::of(info.and_then(|i| i.usage.as_ref()), info.and_then(|i| i.live.as_ref()), now)
    }

    fn signed_in(&self, id: &str) -> bool {
        self.info.get(id).is_some_and(|i| i.signed_in)
    }

    /// Ist das Limit dieses Kontos erreicht (100 %)? Nur für die Anzeige und das Lagebild;
    /// gewechselt wird schon vorher ([`AccountsInput::due_ids`]).
    pub fn full(&self, id: &str, now: f64) -> bool {
        let s = self.standing(id, now);
        s.session.is_some_and(|p| p >= 100) || s.week.is_some_and(|p| p >= 100)
    }

    /// Die Ids aller Konten, die verlassen werden sollen (`Standing::due`).
    pub fn due_ids(&self, now: f64) -> Vec<&str> {
        self.accounts.iter().map(|a| a.id.as_str()).filter(|id| self.standing(id, now).due()).collect()
    }

    /// Unter welchem Konto das Deck selbst `claude` aufruft (Lagebild): das Standardkonto,
    /// solange es angemeldet und nicht voll ist, sonst das erste solche. Gibt es keins,
    /// bleibt es beim Standardkonto. Das Hauptkonto gilt immer als angemeldet.
    pub fn service_account(&self, now: f64) -> &str {
        let usable = |id: &str| (id == MAIN || self.signed_in(id)) && !self.full(id, now);
        if usable(self.default) {
            return self.default;
        }
        self.accounts.iter().map(|a| a.id.as_str()).find(|id| usable(id)).unwrap_or(self.default)
    }

    /// Unter welchem Konto ein neuer Agent startet: das Standardkonto, solange es angemeldet
    /// ist, sonst das Hauptkonto. Unter einem abgemeldeten stünde claude nur vor der
    /// Anmeldung; zieht der Agent nachher um, sobald der Standard wieder angemeldet ist.
    pub fn start_account(&self) -> &str {
        if self.default == MAIN || self.signed_in(self.default) { self.default } else { MAIN }
    }

    /// Wohin der Standard wechselt, wenn er verlassen wird (`account_choice::target`).
    pub fn target(&self, now: f64) -> Option<&str> {
        let choices: Vec<Choice> = self
            .accounts
            .iter()
            .map(|a| Choice { id: &a.id, signed_in: self.signed_in(&a.id), standing: self.standing(&a.id, now) })
            .collect();
        target(&choices, Some(self.default))
    }

    /// Die Modell-Limits eines Kontos (`model_limit`).
    pub fn model_limits(&self, id: &str, now: f64) -> ModelLimits {
        let info = self.info.get(id);
        ModelLimits::of(info.and_then(|i| i.usage.as_ref()), info.map_or(&[][..], |i| &i.model_hits), now)
    }

    /// Die Konten, die für eines der Modelle `models` (Anzeigenamen der Chats) fällig sind.
    pub fn model_due_ids(&self, models: &[String], now: f64) -> Vec<&str> {
        let due = |id: &str| {
            let l = self.model_limits(id, now);
            models.iter().any(|m| l.due_for(m).is_some_and(|lim| !crate::model_limit::is_opus(lim)))
        };
        self.accounts.iter().map(|a| a.id.as_str()).filter(|id| due(id)).collect()
    }

    /// Wie [`AccountsInput::target`], mit Luft für die Modelle `models` (`strict`: nur dann).
    pub fn target_for(&self, models: &[String], strict: bool, now: f64) -> Option<&str> {
        let choices: Vec<Choice> = self
            .accounts
            .iter()
            .map(|a| Choice { id: &a.id, signed_in: self.signed_in(&a.id), standing: self.standing(&a.id, now) })
            .collect();
        let room = |id: &str| {
            let l = self.model_limits(id, now);
            models.iter().all(|m| l.room_for(m))
        };
        target_with_models(&choices, Some(self.default), room, strict)
    }

    /// Pille der Kachel und, wenn der Agent umzieht, der Statustext dazu („wechselt zu
    /// Privat“, vor dem Ende der Antwort „nach Antwort → Privat“). `status` ist der
    /// gezeigte Status der Kachel.
    pub fn tile(&self, slot: &str, status: Status, now: f64, lang: Lang) -> (TileAccount, Option<String>) {
        let a = self.agent(slot);
        if let Some(model) = self.in_flight.get(slot).and_then(|to| to.strip_prefix(MODEL_RESTART)) {
            let text = format!("{} {model}", lang.l("wechselt zu", "switching to"));
            return (self.tile_account(&a, None, false, now), Some(text));
        }
        let (moving_to, after_answer) = match self.in_flight.get(slot) {
            Some(to) => (Some(self.label(to)), false),
            None if a.moving() => (Some(self.label(&a.target)), !turn_over(status)),
            None => (None, false),
        };
        let text = moving_to.as_ref().map(|to| {
            if after_answer {
                format!("{} → {to}", lang.l("nach Antwort", "after reply"))
            } else {
                format!("{} {to}", lang.l("wechselt zu", "switching to"))
            }
        });
        (self.tile_account(&a, moving_to, after_answer, now), text)
    }

    fn tile_account(&self, a: &AgentAccount, moving_to: Option<String>, after_answer: bool, now: f64) -> TileAccount {
        let run = resolve(self.accounts, &a.running);
        TileAccount {
            id: run.id.clone(),
            label: run.label.clone(),
            index: index_of(self.accounts, &run.id) as u32,
            pinned: a.pinned,
            moving_to,
            after_answer,
            full: self.full(&run.id, now),
        }
    }

    /// Die Kontenliste. `alive` sind die Slots der offenen Agenten: nur sie zählen in
    /// `agents` (ein Eintrag eines längst geschlossenen Slots zählt nicht).
    pub fn views(&self, alive: &[String], now: f64, lang: Lang) -> Vec<AccountView> {
        self.accounts
            .iter()
            .enumerate()
            .map(|(i, a)| {
                let info = self.info.get(&a.id);
                let signed_in = info.is_some_and(|i| i.signed_in);
                AccountView {
                    id: a.id.clone(),
                    label: a.label.clone(),
                    index: i as u32,
                    is_default: a.id == self.default,
                    signed_in,
                    mail: info.and_then(|i| i.mail.clone()),
                    agents: alive.iter().filter(|s| self.agent(s).running == a.id).count() as u32,
                    usage: info.filter(|_| signed_in).and_then(|i| i.usage.as_ref()).map(|s| usage_view(s, now, lang)),
                }
            })
            .collect()
    }

    /// Hinweis über der Leiste, wenn das Standardkonto nicht angemeldet oder sein Limit
    /// erreicht ist; mit Ziel, wenn ein anderes Konto frei ist.
    pub fn notice(&self, now: f64, lang: Lang) -> Option<AccountNotice> {
        let signed_out = self.default != MAIN && !self.signed_in(self.default);
        if !signed_out && !self.full(self.default, now) {
            return None;
        }
        let name = self.label(self.default);
        let target = self.target(now);
        let text = match (signed_out, target.is_some(), lang.is_english()) {
            (true, true, false) => format!("{name} ist nicht angemeldet."),
            (true, true, true) => format!("{name} is not signed in."),
            (true, false, false) => format!("{name} ist nicht angemeldet, kein anderes Konto ist frei."),
            (true, false, true) => format!("{name} is not signed in, no other account is free."),
            (false, true, false) => format!("Limit von {name} erreicht."),
            (false, true, true) => format!("{name} has reached its limit."),
            (false, false, false) => format!("Limit von {name} erreicht, kein anderes Konto ist frei."),
            (false, false, true) => format!("{name} has reached its limit, no other account is free."),
        };
        Some(AccountNotice { text, target_id: target.map(String::from), target_label: target.map(|t| self.label(t)) })
    }

    /// Einträge des Untermenüs „Konto“ einer Kachel: Text, Konto (`None` = folgt dem
    /// Standard) und ob der Haken dort sitzt.
    pub fn menu(&self, slot: &str, lang: Lang) -> Vec<(String, Option<String>, bool)> {
        let pin = self.slots.get(slot).and_then(SlotAccount::pin).map(|p| resolve(self.accounts, p).id.clone());
        let mut rows = vec![(lang.l("Folgt Standard", "Follows default").to_string(), None, pin.is_none())];
        rows.extend(self.accounts.iter().map(|a| (a.label.clone(), Some(a.id.clone()), pin.as_deref() == Some(a.id.as_str()))));
        rows
    }
}
