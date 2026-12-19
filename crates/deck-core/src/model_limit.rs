//! Das Wochenlimit eines einzelnen Modells (`weekly_scoped` mit `scope.model`).
//!
//! Neben 5 Stunden und Woche hat ein Konto je Modell ein eigenes Wochenlimit. Es zählt nur
//! für Chats, die dieses Modell fahren: der Anzeigename des Chats enthält den Modellnamen
//! des Limits (ohne Groß/Klein). Bei Arbeitern zählt der `--model`-Wert, in beide
//! Richtungen enthalten ([`matches_either`]).
//!
//! * Fällig ist ein Konto für ein Modell ab [`SWITCH_AT`] oder wenn ein Chat dort an genau
//!   diesem Limit stehenblieb (`api_stop::model_limit_hit`); Luft hat es unter
//!   [`WEEK_ROOM`] oder ohne solches Limit. Der Abstand zwischen beiden hält das Hin und Her fern.
//! * Hat kein Konto Luft für das Modell, weicht der Chat am selben Konto auf Opus aus
//!   ([`fallback_model`]) und merkt sich sein gewünschtes Modell ([`SlotModel`]); sobald
//!   ein Konto wieder Luft hat (Umzug oder Reset), bekommt er es zurück.
//! * Opus selbst weicht nie aus: es gibt nichts dahinter.

use serde::{Deserialize, Serialize};

use crate::account_choice::{SWITCH_AT, WEEK_ROOM};
use crate::claude::usage::{UsageSnapshot, expire_limits};

/// Datei im App-Ordner: Slot → [`SlotModel`].
pub const SLOT_MODEL_FILE: &str = "slot_model.json";

/// Ab dieser Kontextgröße (Tokens) braucht das Ausweichmodell das große Fenster.
pub const BIG_CONTEXT: f64 = 200_000.0;

/// Das Modell, auf das ausgewichen wird.
pub const FALLBACK: &str = "opus";

/// Was ein ausweichender Slot sich merkt (`slot_model.json`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SlotModel {
    /// Der `--model`-Wert vor dem Ausweichen (`model_id` der Statuszeile).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_id: Option<String>,
    /// Anzeigename vor dem Ausweichen, zum Abgleich mit dem Limit.
    pub name: String,
    /// Seit wann (Unix-Sekunden): erst eine jüngere Meldung der Statuszeile zählt.
    #[serde(default)]
    pub at: f64,
}

/// Fährt ein Chat mit diesem Anzeigenamen das Modell dieses Limits?
pub fn drives(chat: &str, limit_model: &str) -> bool {
    let (c, l) = (chat.trim().to_lowercase(), limit_model.trim().to_lowercase());
    !l.is_empty() && c.contains(&l)
}

/// Für Arbeiter: `--model`-Wert und Modellname, einer im anderen enthalten.
pub fn matches_either(model: &str, limit_model: &str) -> bool {
    let (m, l) = (model.trim().to_lowercase(), limit_model.trim().to_lowercase());
    !m.is_empty() && !l.is_empty() && (m.contains(&l) || l.contains(&m))
}

pub fn is_opus(name: &str) -> bool {
    name.to_lowercase().contains("opus")
}

/// `opus`, bei großem Kontextfenster `opus[1m]`: sonst verlöre der Chat beim Fortsetzen
/// seinen Kontext.
pub fn fallback_model(model_id: Option<&str>, ctx_tokens: Option<f64>) -> String {
    let big = model_id.is_some_and(|m| m.to_lowercase().contains("[1m]")) || ctx_tokens.is_some_and(|t| t > BIG_CONTEXT);
    if big { format!("{FALLBACK}[1m]") } else { FALLBACK.to_string() }
}

/// Die Modell-Limits eines Kontos: Prozent je Modell (hinter dem Reset unbekannt) und
/// Modelle, an deren Limit ein Chat dort gerade steht.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModelLimits {
    pub limits: Vec<(String, Option<i64>)>,
    pub hits: Vec<String>,
}

impl ModelLimits {
    pub fn of(snap: Option<&UsageSnapshot>, hits: &[String], now: f64) -> ModelLimits {
        let limits = snap
            .map(|s| expire_limits(&s.limits, now))
            .unwrap_or_default()
            .into_iter()
            .filter(|l| l.kind == "weekly_scoped")
            .filter_map(|l| l.model.map(|m| (m, l.percent)))
            .collect();
        ModelLimits { limits, hits: hits.to_vec() }
    }

    /// Das Limit, das für ein Modell fällig ist (`matches(limit_model)`), mit seinem Namen.
    pub fn due_by(&self, matches: impl Fn(&str) -> bool) -> Option<&str> {
        let hit = self.hits.iter().map(String::as_str).find(|m| matches(m));
        let polled = self.limits.iter().find(|(m, p)| matches(m) && p.is_some_and(|p| p >= SWITCH_AT)).map(|(m, _)| m.as_str());
        hit.or(polled)
    }

    pub fn room_by(&self, matches: impl Fn(&str) -> bool) -> bool {
        !self.hits.iter().any(|m| matches(m)) && self.limits.iter().filter(|(m, _)| matches(m)).all(|(_, p)| p.is_none_or(|p| p < WEEK_ROOM))
    }

    /// Fällig für einen Chat mit diesem Anzeigenamen?
    pub fn due_for(&self, chat: &str) -> Option<&str> {
        self.due_by(|l| drives(chat, l))
    }

    pub fn room_for(&self, chat: &str) -> bool {
        self.room_by(|l| drives(chat, l))
    }
}

/// Was ein Chat über sein Modell meldet (`<slot>.live.json`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ChatModel {
    /// Anzeigename (`model`).
    pub name: Option<String>,
    /// `--model`-Wert (`model_id`, mit `[1m]` bei großem Fenster).
    pub model_id: Option<String>,
    pub ctx_tokens: Option<f64>,
    /// Zeit der Meldung.
    pub ts: f64,
}

impl ChatModel {
    /// Das Modell, das der Chat haben will: das gemerkte, solange er ausweicht.
    pub fn wanted<'a>(&'a self, memo: Option<&'a SlotModel>) -> Option<&'a str> {
        memo.map(|m| m.name.as_str()).or(self.name.as_deref())
    }

    fn opus(&self) -> bool {
        self.name.as_deref().is_some_and(is_opus) || self.model_id.as_deref().is_some_and(is_opus)
    }
}

/// Was mit dem Modell eines Chats geschieht.
#[derive(Debug, Clone, PartialEq)]
pub enum ModelStep {
    Stay,
    /// Auf `model` ausweichen und `memo` merken; `limit` ist das volle Modell.
    Fallback { model: String, limit: String, memo: SlotModel },
    /// Zurück auf das gemerkte Modell (`None` = es war unbekannt: Vorgabe neuer Agenten).
    Return { model: Option<String> },
    /// Der Chat fährt längst etwas anderes (etwa per `/model`): der Merker gilt nicht mehr.
    Forget,
}

/// Am Konto, unter dem der Chat läuft (`here`), um `now`.
pub fn in_place(chat: &ChatModel, memo: Option<&SlotModel>, here: &ModelLimits, now: f64) -> ModelStep {
    if let Some(m) = memo
        && (chat.opus() || chat.name.is_none())
    {
        return if here.room_for(&m.name) { ModelStep::Return { model: m.model_id.clone() } } else { ModelStep::Stay };
    }
    if let Some(step) = fallback(chat, here, now) {
        return step;
    }
    // Erst eine Meldung nach dem Ausweichen zeigt das Modell des neuen Prozesses.
    match memo {
        Some(m) if chat.ts > m.at => ModelStep::Forget,
        _ => ModelStep::Stay,
    }
}

/// Beim Umzug auf ein Konto mit diesen Limits (`there`): gleich mit dem passenden Modell
/// fortsetzen, statt danach noch einmal neu zu starten.
pub fn on_move(chat: &ChatModel, memo: Option<&SlotModel>, there: &ModelLimits, now: f64) -> ModelStep {
    match memo {
        Some(m) if chat.opus() || chat.name.is_none() => {
            if there.room_for(&m.name) { ModelStep::Return { model: m.model_id.clone() } } else { ModelStep::Stay }
        }
        _ => fallback(chat, there, now).unwrap_or(ModelStep::Stay),
    }
}

fn fallback(chat: &ChatModel, limits: &ModelLimits, now: f64) -> Option<ModelStep> {
    let name = chat.name.as_deref().filter(|_| !chat.opus())?;
    let limit = limits.due_for(name).filter(|l| !is_opus(l))?;
    Some(ModelStep::Fallback {
        model: fallback_model(chat.model_id.as_deref(), chat.ctx_tokens),
        limit: limit.to_string(),
        memo: SlotModel { model_id: chat.model_id.clone(), name: name.to_string(), at: now },
    })
}

#[cfg(test)]
#[path = "model_limit_tests.rs"]
mod tests;

/// Kürzester Abstand zweier Neustarts eines Slots am selben Konto wegen des Modells.
pub const RESTART_GAP_S: f64 = 600.0;
/// Zwei Neustarts in diesem Fenster, dann gibt die Regel für den Slot auf.
pub const GIVE_UP_WINDOW_S: f64 = 1800.0;

/// Was die Bremse zu einem Neustart am selben Konto sagt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Brake {
    Go,
    /// Der letzte Neustart ist keine [`RESTART_GAP_S`] her.
    Wait,
    /// Eben aufgegeben (einmal ins Protokoll).
    GaveUp,
    /// Schon aufgegeben, Konto und Zahlen sind dieselben.
    Held,
}

/// Bremse gegen Neustart-Schleifen eines Slots: meldet die Statuszeile nach dem Ausweichen
/// weiter das volle Modell (etwa nach `/model` von Hand), startete das Deck sonst je Takt neu.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RestartBrake {
    at: Vec<f64>,
    gave_up: Option<String>,
}

impl RestartBrake {
    /// `key` beschreibt Konto und Auslastung ([`brake_key`]); ändert er sich, gilt die Bremse neu.
    pub fn check(&mut self, key: &str, now: f64) -> Brake {
        match &self.gave_up {
            Some(k) if k == key => return Brake::Held,
            Some(_) => *self = RestartBrake::default(),
            None => {}
        }
        self.at.retain(|t| now - t < GIVE_UP_WINDOW_S);
        if self.at.len() >= 2 {
            self.gave_up = Some(key.to_string());
            return Brake::GaveUp;
        }
        if self.at.last().is_some_and(|t| now - t < RESTART_GAP_S) {
            return Brake::Wait;
        }
        Brake::Go
    }

    pub fn note(&mut self, now: f64) {
        self.at.push(now);
    }
}

/// Konto und Modell-Limits als Schlüssel der Bremse.
pub fn brake_key(account: &str, limits: &ModelLimits) -> String {
    format!("{account}|{:?}|{:?}", limits.limits, limits.hits)
}
