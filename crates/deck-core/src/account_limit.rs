//! Limit eines Kontos erreicht: welches Konto voll ist, welches sich als Ausweg anbietet
//! und wann das Deck von selbst wechselt.
//!
//! * Voll ist ein Konto, wenn Session oder Woche bekannt und bei 100 % oder darüber ist.
//!   Ein Limit hinter seinem Reset ist keine Zahl mehr (`claude::usage::expire_limits`),
//!   also auch nicht voll.
//! * Vorschlag ist das angemeldete, nicht volle Konto mit dem kleinsten Höchstwert aus
//!   Session und Woche. Ein Konto ohne jede Zahl kommt zuletzt: niemand weiß, wie es steht.
//! * Das Deck setzt den Standard selbst auf den Vorschlag, einmal je vollem Konto ([`AutoMemo`]): wer danach von Hand zurückstellt,
//!   bleibt dort, bis das Konto wieder Luft hatte.

use std::collections::BTreeSet;

use crate::claude::usage::{UsageSnapshot, expire_limits, session_of};

/// Auslastung eines Kontos in Prozent; `None` = unbekannt oder hinter dem Reset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Load {
    pub session: Option<i64>,
    pub week: Option<i64>,
}

impl Load {
    /// Die Zahlen aus dem Stand des Pollers, mit dem Blick von `now`: der Poller entwertet
    /// abgelaufene Limits nur beim Abruf, hier zählt die Uhr.
    pub fn of(snap: &UsageSnapshot, now: f64) -> Load {
        let limits = expire_limits(&snap.limits, now);
        Load {
            session: session_of(&limits).and_then(|l| l.percent),
            week: limits.iter().find(|l| l.kind == "weekly_all").and_then(|l| l.percent),
        }
    }

    pub fn full(&self) -> bool {
        self.session.is_some_and(|p| p >= 100) || self.week.is_some_and(|p| p >= 100)
    }

    /// Der höhere der bekannten Werte; `None`, wenn keiner bekannt ist.
    pub fn worst(&self) -> Option<i64> {
        self.session.into_iter().chain(self.week).max()
    }
}

/// Ein Konto aus Sicht der Limit-Regeln.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate<'a> {
    pub id: &'a str,
    pub signed_in: bool,
    pub load: Load,
}

/// Das Konto, auf das sich ein Wechsel lohnt; `None` = keines frei. `from` (das volle
/// Standardkonto) schlägt sich nie selbst vor. Bei Gleichstand gewinnt die Reihenfolge
/// der Liste.
pub fn suggestion<'a>(candidates: &[Candidate<'a>], from: &str) -> Option<&'a str> {
    candidates
        .iter()
        .filter(|c| c.id != from && c.signed_in && !c.load.full())
        .min_by_key(|c| c.load.worst().unwrap_or(i64::MAX))
        .map(|c| c.id)
}

/// Welche Konten das Deck schon einmal von selbst verlassen hat, seit sie voll sind.
#[derive(Debug, Clone, Default)]
pub struct AutoMemo {
    left: BTreeSet<String>,
}

impl AutoMemo {
    /// Soll das Deck jetzt von `default` auf `suggestion` wechseln? Nur, wenn `default`
    /// voll ist, es einen Vorschlag gibt und das Deck dieses Konto nicht schon einmal
    /// verlassen hat. Ein Konto, das nicht mehr voll ist, gilt wieder als unverbraucht.
    /// `Some(ziel)` vermerkt den Wechsel gleich.
    pub fn switch<'a>(&mut self, default: &str, full: &[&str], suggestion: Option<&'a str>) -> Option<&'a str> {
        self.left.retain(|id| full.contains(&id.as_str()));
        if !full.contains(&default) || self.left.contains(default) {
            return None;
        }
        let to = suggestion?;
        self.left.insert(default.to_string());
        Some(to)
    }
}
