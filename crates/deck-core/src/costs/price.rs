//! Was eine Antwort kostet: API-Preise je Modell, umgerechnet in Input-Tokens von Opus 5.5.
//!
//! **Kosten statt Tokens.** Roh gezählt sind über 95 % der Tokens Cache-Lesen, weil jede
//! Antwort das ganze Gespräch noch einmal mitschickt; die Summe sagt über die Kosten
//! nichts. Jede Antwort zählt darum mit den API-Preisen ihres Modells ([`PRICES`], von
//! platform.claude.com/docs/en/about-claude/pricing, abgerufen 16.11.2026, geprüft
//! 24.12.2026), umgerechnet in Input-Tokens von Opus 5.5 ([`UNIT_USD_PER_MTOK`]). So
//! lassen sich Modelle zusammenzählen, und eine Fable-Antwort zählt doppelt so viel wie
//! dieselbe mit Opus.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Preise in $ je Mio. Tokens.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Price {
    pub input: f64,
    pub write_5m: f64,
    pub write_1h: f64,
    pub read: f64,
    pub output: f64,
}

const fn p(input: f64, write_5m: f64, write_1h: f64, read: f64, output: f64) -> Price {
    Price { input, write_5m, write_1h, read, output }
}

/// API-Preise je Modell (Standard-Tempo). Haiku 5.5 kostet ab 100 000 Tokens im Prompt das
/// Fünffache ([`HAIKU_LONG`]). Ein Modell, das hier fehlt, zählt nicht mit (das
/// Protokoll nennt es).
pub const PRICES: [(&str, Price); 7] = [
    ("claude-opus-5-6", p(4.0, 5.0, 8.0, 0.20, 20.0)),
    ("claude-sonnet-5-6", p(2.0, 2.50, 4.0, 0.10, 10.0)),
    ("claude-opus-5-5", p(4.0, 5.0, 8.0, 0.20, 20.0)),
    ("claude-fable-5-2", p(8.0, 10.0, 16.0, 0.20, 40.0)),
    ("claude-sonnet-5-5", p(2.0, 2.50, 4.0, 0.10, 10.0)),
    ("claude-haiku-5-5", p(0.10, 0.125, 0.20, 0.01, 0.50)),
    ("claude-opus-5", p(5.0, 6.25, 10.0, 0.50, 25.0)),
];
/// Haiku 5.5 mit mehr als 100 000 Tokens im Prompt.
pub const HAIKU_LONG: Price = p(0.50, 0.625, 1.0, 0.05, 2.50);
/// Einheit der Kosten: Input von Opus 5.5, $ je Mio. Tokens.
pub const UNIT_USD_PER_MTOK: f64 = 4.0;

/// Preis einer Antwort; `None` = unbekanntes Modell oder ein anderes Tempo als Standard.
pub fn price_for(model: &str, prompt_tokens: u64, speed: Option<&str>) -> Option<Price> {
    if speed.is_some_and(|s| s != "standard") {
        return None;
    }
    if model == "claude-haiku-5-5" && prompt_tokens > 100_000 {
        return Some(HAIKU_LONG);
    }
    PRICES.iter().find(|(m, _)| *m == model).map(|(_, p)| *p)
}

/// Kosten einer Antwort je Bestandteil, in Input-Tokens von Opus 5.5.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CostMix {
    pub input: f64,
    pub output: f64,
    /// Cache schreiben (5 Min. und 1 Std.).
    pub write: f64,
    /// Cache lesen.
    pub read: f64,
}

impl CostMix {
    pub fn total(&self) -> f64 {
        self.input + self.output + self.write + self.read
    }

    pub(crate) fn add(&mut self, o: &CostMix) {
        self.input += o.input;
        self.output += o.output;
        self.write += o.write;
        self.read += o.read;
    }

    pub(crate) fn rounded(self) -> CostMix {
        CostMix { input: self.input.round(), output: self.output.round(), write: self.write.round(), read: self.read.round() }
    }
}

/// Rohe Tokens einer Antwort.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Usage {
    pub input: u64,
    pub output: u64,
    pub write_5m: u64,
    pub write_1h: u64,
    pub read: u64,
}

/// Kosten dieser Tokens zu diesem Preis.
pub fn cost(u: &Usage, p: &Price) -> CostMix {
    let k = |tokens: u64, usd: f64| tokens as f64 * usd / UNIT_USD_PER_MTOK;
    CostMix {
        input: k(u.input, p.input),
        output: k(u.output, p.output),
        write: k(u.write_5m, p.write_5m) + k(u.write_1h, p.write_1h),
        read: k(u.read, p.read),
    }
}
