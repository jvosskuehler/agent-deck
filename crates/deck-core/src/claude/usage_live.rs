//! Auslastung eines Kontos aus der letzten Antwort, nicht aus dem Poller.
//!
//! Claude Code nennt die Auslastung in jeder Antwort: die Statuszeile bekommt sie als
//! `rate_limits`, ein `claude -p` als `rate_limit_event`. Wer sie sieht, schreibt sie je
//! Konto nach `state\usage-live\<konto>.json`. Der Poller fragt nur alle 2 bis 15 Minuten,
//! für einen Wechsel kurz vor dem Limit ist das zu alt.

use std::io;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::claude::usage::{Limit, UsageSnapshot};
use crate::field::number;
use crate::isotime::utc_stamp;
use crate::paths::{load_json, save_json};

pub const DIR_NAME: &str = "usage-live";

/// Unter diesem Namen melden Agenten in WSL: die Distro hat ihre eigene Anmeldung. Keine
/// gültige Konto-Id, damit nie ein Konto so heißt.
pub const WSL_LOGIN: &str = "main-wsl";

/// Ein Fenster (5 Stunden oder Woche): Prozent und Reset in Unix-Sekunden.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Window {
    pub percent: i64,
    pub resets_at: Option<f64>,
}

impl Window {
    /// Hinter seinem Reset ist ein Fenster keine Zahl mehr.
    pub fn expired(&self, now: f64) -> bool {
        self.resets_at.is_some_and(|at| at <= now)
    }
}

/// Der Stand aus einer Antwort. `ts` ist die Zeit der Antwort.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Live {
    pub ts: f64,
    pub session: Option<Window>,
    pub week: Option<Window>,
}

impl Live {
    /// `rate_limits` aus dem JSON der Statuszeile (`used_percentage`, `resets_at`).
    pub fn from_statusline(rate_limits: &Value, now: f64) -> Option<Live> {
        let window = |key: &str| {
            let w = rate_limits.get(key)?;
            Some(Window { percent: number(w.get("used_percentage"))?.round() as i64, resets_at: number(w.get("resets_at")) })
        };
        Live { ts: now, session: window("five_hour"), week: window("seven_day") }.some()
    }

    /// `rate_limit_info` eines `rate_limit_event` (`unifiedWindows`, Anteil 0 bis 1).
    pub fn from_event(info: &Value, now: f64) -> Option<Live> {
        let windows = info.get("unifiedWindows")?;
        let window = |key: &str| {
            let w = windows.get(key)?;
            Some(Window { percent: (number(w.get("utilization"))? * 100.0).round() as i64, resets_at: number(w.get("resetsAt")) })
        };
        Live { ts: now, session: window("five_hour"), week: window("seven_day") }.some()
    }

    fn some(self) -> Option<Live> {
        (self.session.is_some() || self.week.is_some()).then_some(self)
    }

    /// Ein Fenster, das die neue Antwort nicht nennt, bleibt aus der alten stehen.
    pub fn over(self, old: Option<Live>) -> Live {
        Live { ts: self.ts, session: self.session.or(old.and_then(|o| o.session)), week: self.week.or(old.and_then(|o| o.week)) }
    }

    pub fn to_json(&self) -> Value {
        let window = |w: &Option<Window>| w.map(|w| json!({"percent": w.percent, "resets_at": w.resets_at}));
        json!({"ts": self.ts, "session": window(&self.session), "week": window(&self.week)})
    }

    pub fn parse(v: &Value) -> Option<Live> {
        let window = |key: &str| {
            let w = v.get(key)?;
            Some(Window { percent: number(w.get("percent"))?.round() as i64, resets_at: number(w.get("resets_at")) })
        };
        Live { ts: number(v.get("ts"))?, session: window("session"), week: window("week") }.some()
    }
}

pub fn path(state_dir: &Path, account: &str) -> PathBuf {
    state_dir.join(DIR_NAME).join(format!("{account}.json"))
}

pub fn read(state_dir: &Path, account: &str) -> Option<Live> {
    load_json(&path(state_dir, account)).as_ref().and_then(Live::parse)
}

/// Schreibt den Stand über den vorhandenen; ein älterer Stand überschreibt nie einen neueren.
pub fn write(state_dir: &Path, account: &str, live: Live) -> io::Result<()> {
    let old = read(state_dir, account);
    if old.is_some_and(|o| o.ts > live.ts) {
        return Ok(());
    }
    save_json(&path(state_dir, account), &live.over(old).to_json())
}

/// Der Stand des Pollers mit den Zahlen der letzten Antwort, wenn sie frischer sind: so
/// zeigt die Oberfläche dieselben Zahlen, nach denen das Deck entscheidet. Limits, die eine
/// Antwort nicht nennt (je Modell), bleiben vom Poller.
pub fn freshen(snap: &UsageSnapshot, live: &Live, now: f64) -> UsageSnapshot {
    let mut out = snap.clone();
    if snap.ts.is_some_and(|t| t >= live.ts) {
        return out;
    }
    let session = |l: &Limit| l.group == "session" || l.kind == "session";
    let week = |l: &Limit| l.kind == "weekly_all";
    let mut changed = false;
    for (window, pick) in [(live.session, &session as &dyn Fn(&Limit) -> bool), (live.week, &week)] {
        let Some(w) = window.filter(|w| !w.expired(now)) else { continue };
        let Some(limit) = out.limits.iter_mut().find(|l| pick(l)) else { continue };
        limit.percent = Some(w.percent);
        limit.severity.clear();
        limit.stale = false;
        if let Some(at) = w.resets_at {
            limit.resets_at = Some(utc_stamp(at as i64).replace(' ', "T"));
        }
        changed = true;
    }
    if changed {
        let first = out.limits.iter().find(|l| session(l)).cloned();
        out.session_percent = first.as_ref().and_then(|l| l.percent);
        out.session_severity = first.as_ref().map(|l| l.severity.clone()).unwrap_or_default();
        out.session_resets_at = first.and_then(|l| l.resets_at);
        out.ts = Some(live.ts);
    }
    out
}
