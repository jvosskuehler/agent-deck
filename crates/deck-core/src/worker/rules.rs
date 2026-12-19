//! Regeln des Aufsehers: wann er das Konto wechselt, wie oft er neu startet und wie
//! lange er wartet, wenn kein Konto Luft hat.
//!
//! Ein Arbeiter wechselt früher als eine Sitzung mit Fenster ([`SWITCH_AT`] statt
//! `account_choice::SWITCH_AT`): er hängt nur seine Junction um, das kostet nichts.

use crate::account_choice::{Choice, Standing, target_with_models};
use crate::claude::usage_live::{Live, Window};
use serde_json::{Map, Value};

/// Ab hier wechselt ein Arbeiter das Konto.
pub const SWITCH_AT: i64 = 90;
/// Höchstens ein selbsttätiger Wechsel in dieser Zeit, gegen Hin und Her.
pub const SWITCH_GAP_S: f64 = 600.0;
/// Höchstens [`MAX_RESTARTS`] Neustarts in diesem Fenster, sonst gilt der Arbeiter als gescheitert.
pub const RESTART_WINDOW_S: f64 = 600.0;
pub const MAX_RESTARTS: usize = 3;
/// Längster Schlaf am Stück, wenn kein Konto Luft hat; danach wird neu geprüft.
pub const MAX_WAIT_S: f64 = 1800.0;
const MIN_WAIT_S: f64 = 60.0;
/// Nach dem Reset kurz warten, bis der Poller und die Antworten ihn auch zeigen.
const AFTER_RESET_S: f64 = 30.0;

/// So lange nach einem Wechsel kann noch die Antwort auf eine Anfrage kommen, die unter dem
/// alten Konto lief.
pub const LEFT_ECHO_S: f64 = 300.0;

/// Stammt `event` noch vom verlassenen Konto? Kurz nach dem Wechsel und mit denselben Resets
/// wie dessen letzter Stand: ja. Unter dem neuen Konto gezählt, sähe dieses so voll aus wie
/// das alte.
pub fn from_left_account(event: &Live, left: &Live, left_at: f64, now: f64) -> bool {
    let reset = |w: Option<Window>| w.and_then(|w| w.resets_at);
    let pairs = [(reset(event.session), reset(left.session)), (reset(event.week), reset(left.week))];
    let known: Vec<_> = pairs.iter().filter(|(a, b)| a.is_some() && b.is_some()).collect();
    now - left_at < LEFT_ECHO_S && !known.is_empty() && known.iter().all(|(a, b)| a == b)
}

/// Die Nachricht, mit der eine fortgesetzte Sitzung weitermacht.
pub const RESUME_PROMPT: &str = "Die Sitzung wurde unterbrochen und fortgesetzt. Mach dort weiter, wo du aufgehört hast, \
und bring den Auftrag zu Ende. Laufende Unteragenten setzt du per SendMessage fort, statt neue zu starten.";

/// Ist das Konto eines Arbeiters fällig?
pub fn due(s: &Standing) -> bool {
    s.session.is_some_and(|p| p >= SWITCH_AT) || s.week.is_some_and(|p| p >= SWITCH_AT)
}

/// Wohin ein Arbeiter von `current` aus wechselt; `None` = bleiben.
pub fn switch_to<'a>(current: &str, choices: &[Choice<'a>], last_switch: Option<f64>, now: f64) -> Option<&'a str> {
    switch_to_with(current, choices, last_switch, now, |_| true)
}

/// Wie [`switch_to`]; bevorzugt Konten mit Luft für das Modell des Arbeiters (`model_room`).
pub fn switch_to_with<'a>(current: &str, choices: &[Choice<'a>], last_switch: Option<f64>, now: f64, model_room: impl Fn(&str) -> bool) -> Option<&'a str> {
    let mine = choices.iter().find(|c| c.id == current)?;
    if !due(&mine.standing) || last_switch.is_some_and(|at| now - at < SWITCH_GAP_S) {
        return None;
    }
    target_with_models(choices, Some(current), model_room, false)
}

/// Die Neustarts der letzten Zeit.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Restarts {
    at: Vec<f64>,
}

impl Restarts {
    /// Darf jetzt noch einmal neu gestartet werden?
    pub fn allow(&self, now: f64) -> bool {
        self.at.iter().filter(|&&t| now - t < RESTART_WINDOW_S).count() < MAX_RESTARTS
    }

    pub fn note(&mut self, now: f64) {
        self.at.retain(|&t| now - t < RESTART_WINDOW_S);
        self.at.push(now);
    }
}

/// Wie lange schlafen, wenn kein Konto Luft hat: bis zum frühesten Reset in der Zukunft,
/// mindestens eine Minute, höchstens [`MAX_WAIT_S`].
pub fn wait_seconds(resets: &[f64], now: f64) -> f64 {
    let next = resets.iter().copied().filter(|&at| at > now).fold(f64::INFINITY, f64::min);
    if next.is_infinite() {
        return MAX_WAIT_S;
    }
    (next - now + AFTER_RESET_S).clamp(MIN_WAIT_S, MAX_WAIT_S)
}

/// Wochengrenze je Konto für Arbeiter in den Deck-Einstellungen: Konto-Id → Prozent.
pub const WEEK_LIMIT_KEY: &str = "worker_week_limit";

/// Die Wochengrenze eines Kontos; ohne gültigen Eintrag [`SWITCH_AT`].
pub fn week_limit(settings: &Map<String, Value>, account: &str) -> i64 {
    settings.get(WEEK_LIMIT_KEY).and_then(|m| m.get(account)).and_then(Value::as_i64).filter(|p| (1..=100).contains(p)).unwrap_or(SWITCH_AT)
}

/// Die Woche so umrechnen, dass `limit` auf [`SWITCH_AT`] fällt: ab dort ist das Konto
/// fällig und kein Ziel mehr (`WEEK_ROOM` liegt ebenfalls bei 90), darunter wie bisher.
pub fn with_week_limit(s: Standing, limit: i64) -> Standing {
    Standing { week: s.week.map(|p| p * SWITCH_AT / limit.max(1)), ..s }
}

/// Fällig und kein Konto mit Luft: keine neue Runde mehr, nach der laufenden Antwort auf
/// den Reset warten, statt das Konto bis 100 % zu leeren.
pub fn hold(current: &str, choices: &[Choice], model_room: impl Fn(&str) -> bool) -> bool {
    choices.iter().find(|c| c.id == current).is_some_and(|c| due(&c.standing)) && target_with_models(choices, Some(current), model_room, false).is_none()
}
