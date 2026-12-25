//! Das Wochenlimit eines einzelnen Modells: einmal auf Opus ausweichen, zurück stellt nur
//! der Nutzer (`/model` oder das Menü der Kachel). Die Regeln
//! rechnet `deck_core::model_limit`; neu gestartet wird über den Umzug (`account_moves.rs`),
//! bei gleichem Konto ohne Sitzungskopie.
//!
//! Ausgewichen wird erst, wenn das Deck das Konto nicht selbst verlässt: hat ein anderes
//! Konto Luft für das Modell, setzt `account_auto.rs` vorher den Standard dorthin, und der
//! Chat zieht mit seinem Modell um.

use std::collections::{HashMap, HashSet};

use deck_core::account_settle::{DUE_REPLY_WAIT_S, TargetSettle};
use deck_core::account_wait::MoveWait;
use deck_core::accounts::{self, Account};
use deck_core::accounts_view::{AccountsInput, MODEL_RESTART};
use deck_core::agent_flags::flags;
use deck_core::api_stop::{RATE_LIMIT, STOP_ERROR, model_limit_hit};
use deck_core::claude::usage::UsageSnapshot;
use deck_core::field::{number, text};
use deck_core::model_limit::{ChatModel, Fallback, drives, fallback, is_opus};
use deck_core::view::DeckView;

use crate::account_moves::Move;
use crate::applog::note;
use crate::deck::Deck;

/// Schlüssel der Fristen: ein Neustart am selben Konto hat kein anderes Ziel.
const SAME: &str = "model";

/// Was das Deck sich zum Ausweichen im Kopf merkt.
#[derive(Debug, Default)]
pub struct ModelWatch {
    /// Seit wann die Hauptantwort läuft, die gleich unterbrochen wird (`DUE_REPLY_WAIT_S`).
    reply: TargetSettle,
    /// Seit wann nur noch Unteragenten arbeiten.
    helpers: TargetSettle,
    /// Konto, Modell und seit wann ein Chat dort am Limit des Modells stand. Es gilt, bis
    /// der Poller jünger ist: sonst wiche der Chat aus, und sein Anstoß hebt den Beleg auf.
    hits: Vec<(String, String, f64)>,
    /// Slots, deren Warten schon im Protokoll steht.
    told: HashSet<String>,
    /// Slots, die ausgewichen sind und noch kein anderes Modell meldeten: kein zweites Mal,
    /// sonst startete ein Chat, dessen Statuszeile beim vollen Modell bleibt, je Takt neu.
    fallen: HashSet<String>,
}

impl ModelWatch {
    /// Die Modelle, an deren Limit unter `account` gerade ein Chat steht.
    pub fn hits_on(&self, account: &str, usage: Option<&UsageSnapshot>) -> Vec<String> {
        let polled = usage.and_then(|u| u.ts).unwrap_or(0.0);
        self.hits.iter().filter(|(a, _, at)| a == account && polled <= *at).map(|(_, m, _)| m.clone()).collect()
    }

    /// `slot` setzt mit `model` fort; liefert den Namen für die Kachel.
    pub(crate) fn fell(&mut self, slot: &str, model: &str) -> String {
        self.fallen.insert(slot.to_string());
        model_label(model)
    }

    /// Der Neustart scheiterte, der alte Prozess läuft weiter.
    pub(crate) fn undo_fall(&mut self, slot: &str) {
        self.fallen.remove(slot);
    }

    /// Ein Slot wurde geschlossen: der nächste Chat dort darf wieder ausweichen.
    pub fn drop_slot(&mut self, slot: &str) {
        self.forget(slot);
        self.fallen.remove(slot);
    }

    fn forget(&mut self, slot: &str) {
        self.reply.forget(slot);
        self.helpers.forget(slot);
        self.told.remove(slot);
    }
}

impl Move {
    /// Der Wert für die Ansicht (`AccountsInput::in_flight`).
    pub fn in_flight(&self) -> String {
        match &self.model {
            Some(label) if self.from == self.to => format!("{MODEL_RESTART}{label}"),
            _ => self.to.clone(),
        }
    }
}

/// „opus[1m]“ → „Opus (1M)“: so steht es auf der Kachel.
fn model_label(model: &str) -> String {
    let (base, big) = model.split_once('[').map_or((model, false), |(b, rest)| (b, rest.to_lowercase().starts_with("1m")));
    let mut name: String = base.chars().take(1).flat_map(char::to_uppercase).chain(base.chars().skip(1)).collect();
    if big {
        name.push_str(" (1M)");
    }
    name
}

impl Deck {
    /// Was die Statuszeile über das Modell eines Chats meldet.
    pub(crate) fn chat_model(&self, slot: &str) -> ChatModel {
        let live = self.live.get(slot);
        let field = |k: &str| live.and_then(|l| text(l.get(k))).map(str::trim).filter(|v| !v.is_empty()).map(String::from);
        ChatModel {
            name: field("model"),
            model_id: field("model_id"),
            ctx_tokens: live.and_then(|l| number(l.get("ctx_tokens"))),
        }
    }

    /// Die Modelle der Chats in `alive`, die dem Standard folgen (`account_auto.rs`).
    pub(crate) fn following_models(&self, list: &[Account], default: &str, alive: &[String]) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        // Die lebenden Fenster, nicht die gezeigten Kacheln: die gibt es erst nach dem ersten Takt.
        for slot in alive {
            let a = self.agent_of(slot, default, list);
            if a.pinned || a.target != default {
                continue;
            }
            let chat = self.chat_model(slot);
            if let Some(m) = chat.name.filter(|m| !out.contains(m)) {
                out.push(m);
            }
        }
        out
    }

    /// Chats, die am Limit ihres Modells stehen, als Beleg für ihr Konto merken.
    pub(crate) fn remember_model_hits(&mut self, now: f64) {
        let list = self.account_list();
        let polled = |d: &Deck, id: &str| d.services.account_snapshot(id).and_then(|s| s.ts).unwrap_or(0.0);
        let mut hits = std::mem::take(&mut self.acc.model.hits);
        hits.retain(|(a, _, at)| polled(self, a) <= *at);
        for slot in self.wt.alive_slots().into_keys() {
            // Er läuft unter der Anmeldung der anderen Umgebung, sein Limit sagt hier nichts.
            if self.other_sign_in(&slot) {
                continue;
            }
            if self.states.get(&slot).and_then(|s| text(s.get(STOP_ERROR))) != Some(RATE_LIMIT) {
                continue;
            }
            let name = self.chat_model(&slot).name.unwrap_or_default();
            let Some(model) = self.transcript_tail(&slot).and_then(|t| model_limit_hit(&t)).filter(|m| drives(&name, m)) else { continue };
            let account = self.running_account(&slot, &list);
            if !hits.iter().any(|(a, m, _)| *a == account && *m == model) {
                note(format!("Agent {slot}: am Limit von {model} stehengeblieben, Konto {account} gilt dafür als voll"));
                hits.push((account, model, now));
            }
        }
        self.acc.model.hits = hits;
    }

    /// Ist das Konto `running` für das Modell, das der Chat gerade fährt, fällig?
    pub(crate) fn model_due_here(&self, slot: &str, running: &str, list: &[Account], now: f64) -> bool {
        let Some(name) = self.chat_model(slot).name else { return false };
        let (default, info, in_flight) = (self.default_account(list), self.account_info(list, now), HashMap::new());
        let input = AccountsInput { accounts: list, default: &default, slots: &self.store.slot_accounts, info: &info, in_flight: &in_flight, on_server: &self.acc.on_server };
        input.model_limits(running, now).due_for(&name).is_some_and(|l| !is_opus(l))
    }

    /// Weicht der Chat aus, wenn er unter `account` fortsetzt?
    pub(crate) fn fallback_on(&self, slot: &str, account: &str, list: &[Account], now: f64) -> Option<Fallback> {
        let (default, info, in_flight) = (self.default_account(list), self.account_info(list, now), HashMap::new());
        let input = AccountsInput { accounts: list, default: &default, slots: &self.store.slot_accounts, info: &info, in_flight: &in_flight, on_server: &self.acc.on_server };
        fallback(&self.chat_model(slot), &input.model_limits(account, now))
    }

    /// Flags zum Fortsetzen mit genau diesem Modell (ohne `resume_model`: das machte aus
    /// `opus` die Vorgabe neuer Agenten).
    pub(crate) fn resume_flags_with(&self, sid: &str, model: &str, effort: Option<&str>, mode: Option<&str>) -> String {
        let effort = effort.map(String::from).or_else(|| self.chosen_effort().map(String::from));
        flags(Some(sid), Some(model), effort.as_deref(), mode)
    }

    /// Je Takt nach den Umzügen: höchstens einen Chat am selben Konto mit anderem Modell
    /// neu starten (`model_limit::fallback`).
    pub fn drive_model_fallback(&mut self, view: &DeckView, now: f64) {
        if self.session_ending() {
            return;
        }
        self.remember_model_hits(now);
        let list = self.account_list();
        let default = self.default_account(&list);
        let held = self.held_for_resume();
        let info = self.account_info(&list, now);
        let in_flight = HashMap::new();
        for tile in view.blocks.iter().flat_map(|b| b.tiles.iter()) {
            let slot = tile.slot.as_str();
            let a = self.agent_of(slot, &default, &list);
            let busy = self.acc.moves.iter().any(|m| m.slot == slot) || held.iter().any(|h| h == slot);
            let paused = self.acc.retry_after.get(slot).is_some_and(|t| now < *t);
            if self.wt.is_closing(slot) || a.moving() || busy || paused || self.other_sign_in(slot) {
                self.acc.model.forget(slot);
                continue;
            }
            let input = AccountsInput { accounts: &list, default: &default, slots: &self.store.slot_accounts, info: &info, in_flight: &in_flight, on_server: &self.acc.on_server };
            let chat = self.chat_model(slot);
            let Some(step) = fallback(&chat, &input.model_limits(&a.running, now)) else {
                self.acc.model.forget(slot);
                if chat.name.is_some() {
                    self.acc.model.fallen.remove(slot);
                }
                continue;
            };
            if self.acc.model.fallen.contains(slot) {
                continue;
            }
            if self.acc.gaps.open(slot) || !self.reachable(slot) {
                continue;
            }
            let why = if self.acc.resting.contains(slot) { Some(MoveWait::Resting) } else { MoveWait::of(tile.status) };
            let working = why == Some(MoveWait::Working);
            let stuck = working && self.held_on_due_account(slot);
            let helpers_go = stuck && self.acc.model.helpers.settled(slot, SAME, now);
            if !stuck {
                self.acc.model.helpers.forget(slot);
            }
            let cut = working && !stuck && self.acc.model.reply.held_for(slot, SAME, now, DUE_REPLY_WAIT_S);
            if !working || stuck {
                self.acc.model.reply.forget(slot);
            }
            if why.is_some() && !(helpers_go || cut) {
                if self.acc.model.told.insert(slot.to_string()) {
                    note(format!("Agent {slot}: Modellwechsel wartet, der Agent ist nicht frei"));
                }
                continue;
            }
            let label = &accounts::resolve(&list, &a.running).label;
            let others = input.target_for(&[chat.name.clone().unwrap_or_default()], true, now).is_some_and(|t| t != a.running);
            let why = if others { "der Chat bleibt auf diesem Konto" } else { "kein Konto mit Luft dafür" };
            if self.background_holds(slot, now) {
                continue;
            }
            note(format!("Agent {slot}: Modell-Limit von {} auf {label} erreicht, {why}, weiter mit {}", step.limit, step.model));
            let running = a.running.clone();
            if self.start_move_as(slot, &running, &running, &list, now, cut, Some(step)) {
                self.acc.model.forget(slot);
                break;
            }
        }
    }
}
