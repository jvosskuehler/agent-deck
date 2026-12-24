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
//!   ([`fallback`]) und bleibt dort. Zurück stellt ihn nur der Nutzer.
//! * Opus selbst weicht nie aus: es gibt nichts dahinter.

use crate::account_choice::{SWITCH_AT, WEEK_ROOM};
use crate::claude::usage::{UsageSnapshot, expire_limits};

/// Ab dieser Kontextgröße (Tokens) braucht das Ausweichmodell das große Fenster.
pub const BIG_CONTEXT: f64 = 200_000.0;

/// Das Modell, auf das ausgewichen wird.
pub const FALLBACK: &str = "opus";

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
}

impl ChatModel {
    fn opus(&self) -> bool {
        self.name.as_deref().is_some_and(is_opus) || self.model_id.as_deref().is_some_and(is_opus)
    }
}

/// Mit welchem Modell ein Chat fortsetzt, dessen eigenes voll ist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fallback {
    /// Der `--model`-Wert.
    pub model: String,
    /// Das volle Modell.
    pub limit: String,
}

/// Muss der Chat unter einem Konto mit diesen Limits ausweichen?
pub fn fallback(chat: &ChatModel, limits: &ModelLimits) -> Option<Fallback> {
    let name = chat.name.as_deref().filter(|_| !chat.opus())?;
    let limit = limits.due_for(name).filter(|l| !is_opus(l))?;
    Some(Fallback { model: fallback_model(chat.model_id.as_deref(), chat.ctx_tokens), limit: limit.to_string() })
}

#[cfg(test)]
#[path = "model_limit_tests.rs"]
mod tests;
