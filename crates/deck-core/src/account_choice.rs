//! Wann ein Konto verlassen wird und welches als nächstes drankommt.
//!
//! * Fällig ist ein Wechsel kurz vor voll ([`SWITCH_AT`]), nicht erst bei 100 %: dort
//!   scheitern Anfragen schon, und Unteragenten enden mit Fehler.
//! * In Frage kommt ein angemeldetes Konto mit Luft im 5-Stunden-Fenster ([`SESSION_ROOM`])
//!   und in der Woche ([`WEEK_ROOM`]). Eine unbekannte Zahl gilt als Luft.
//! * Es gewinnt das Konto, dessen Woche zuerst endet: was dort übrig ist, verfällt zuerst.
//!   Ein Konto ohne laufende Woche kommt zuletzt, bei Gleichstand das weniger volle, dann
//!   die Reihenfolge der Liste.
//! * Der frischere Wert zählt: die Auslastung aus der letzten Antwort schlägt den Poller.

use crate::claude::usage::{UsageSnapshot, expire_limits, session_of};
use crate::claude::usage_live::{Live, Window};
use crate::isotime::parse_iso;

/// Ab hier wird gewechselt.
pub const SWITCH_AT: i64 = 98;
/// Ein Zielkonto braucht weniger als das im 5-Stunden-Fenster.
pub const SESSION_ROOM: i64 = 80;
/// Ein Zielkonto braucht weniger als das in der Woche.
pub const WEEK_ROOM: i64 = 90;

/// Stand eines Kontos; `None` = unbekannt oder hinter dem Reset. Zeiten in Unix-Sekunden.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Standing {
    pub session: Option<i64>,
    pub week: Option<i64>,
    pub week_resets_at: Option<i64>,
}

impl Standing {
    /// Aus dem Stand des Pollers und dem aus der letzten Antwort, mit dem Blick von `now`.
    pub fn of(snap: Option<&UsageSnapshot>, live: Option<&Live>, now: f64) -> Standing {
        let limits = snap.map(|s| expire_limits(&s.limits, now)).unwrap_or_default();
        let polled_at = snap.and_then(|s| s.ts).unwrap_or(0.0);
        let week_limit = limits.iter().find(|l| l.kind == "weekly_all");
        let polled = Standing {
            session: session_of(&limits).and_then(|l| l.percent),
            week: week_limit.and_then(|l| l.percent),
            week_resets_at: week_limit.filter(|l| l.percent.is_some()).and_then(|l| l.resets_at.as_deref()).and_then(parse_iso).map(|at| at as i64),
        };
        let Some(live) = live.filter(|l| l.ts > polled_at) else { return polled };
        let fresh = |w: Option<Window>| w.filter(|w| !w.expired(now));
        let week = fresh(live.week);
        Standing {
            session: fresh(live.session).map(|w| w.percent).or(polled.session),
            week: week.map(|w| w.percent).or(polled.week),
            week_resets_at: week.and_then(|w| w.resets_at).map(|at| at as i64).or(polled.week_resets_at),
        }
    }

    /// Kurz vor voll: Zeit zu wechseln.
    pub fn due(&self) -> bool {
        self.session.is_some_and(|p| p >= SWITCH_AT) || self.week.is_some_and(|p| p >= SWITCH_AT)
    }

    /// Genug Luft, um als Ziel zu taugen.
    pub fn has_room(&self) -> bool {
        self.session.is_none_or(|p| p < SESSION_ROOM) && self.week.is_none_or(|p| p < WEEK_ROOM)
    }

    fn worst(&self) -> i64 {
        self.session.into_iter().chain(self.week).max().unwrap_or(0)
    }
}

/// Ein Konto aus Sicht der Wahl.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice<'a> {
    pub id: &'a str,
    pub signed_in: bool,
    pub standing: Standing,
}

/// Das nächste Konto; `None` = keines hat Luft, dann wird nicht gewechselt. `from` (das
/// Konto, das verlassen wird) schlägt sich nie selbst vor; `None` = Wahl für einen Start.
pub fn target<'a>(choices: &[Choice<'a>], from: Option<&str>) -> Option<&'a str> {
    choices
        .iter()
        .filter(|c| Some(c.id) != from && c.signed_in && c.standing.has_room())
        .min_by_key(|c| (c.standing.week_resets_at.is_none(), c.standing.week_resets_at.unwrap_or(0), c.standing.worst()))
        .map(|c| c.id)
}

/// Wie [`target`], aber nur unter Konten mit Luft für die verlangten Modelle (`model_room`,
/// `model_limit`). `strict = false`: gibt es keins, zählt die normale Luft allein, denn
/// ein volles 5-Stunden-Fenster oder eine volle Woche wiegt schwerer als ein Modell.
pub fn target_with_models<'a>(choices: &[Choice<'a>], from: Option<&str>, model_room: impl Fn(&str) -> bool, strict: bool) -> Option<&'a str> {
    let roomy: Vec<Choice<'a>> = choices.iter().filter(|c| model_room(c.id)).cloned().collect();
    target(&roomy, from).or_else(|| if strict { None } else { target(choices, from) })
}
