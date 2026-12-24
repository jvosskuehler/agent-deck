//! Grenzen für Arbeiter an einer Stelle: wie voll sie die Woche eines Kontos machen
//! dürfen, wie viele zugleich laufen und wie viele davon je Konto.
//!
//! Eigene Datei statt `deck_settings.json`: die hält das Deck im Speicher und schreibt sie
//! ganz, eine Änderung von außen ginge verloren.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::rules::SWITCH_AT;
use crate::account_choice::Standing;

pub const LIMITS_FILE: &str = "worker_limits.json";
/// Früherer Ort der Wochengrenzen in `deck_settings.json`; gilt, bis es die Datei gibt.
pub const OLD_KEY: &str = "worker_week_limit";
pub const MAX_WORKERS: usize = 8;
/// Mehr Arbeiter auf einem Konto leeren sein 5-Stunden-Fenster in Minuten.
pub const PER_ACCOUNT: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WeekLimit {
    /// 0 = kein Arbeiter auf diesem Konto.
    pub percent: i64,
    /// Danach gilt wieder die Vorgabe (Unix-Sekunden).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Limits {
    pub max_workers: usize,
    pub per_account: usize,
    pub week: BTreeMap<String, WeekLimit>,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { max_workers: MAX_WORKERS, per_account: PER_ACCOUNT, week: BTreeMap::new() }
    }
}

impl Limits {
    /// Aus der Datei; fehlt sie oder ist sie unlesbar, aus den alten Einstellungen.
    pub fn read(file: Option<&Value>, settings: &Map<String, Value>) -> Limits {
        if let Some(l) = file.and_then(|v| serde_json::from_value::<Limits>(v.clone()).ok()) {
            return l;
        }
        let old = settings.get(OLD_KEY).and_then(Value::as_object);
        let week = old.into_iter().flatten().filter_map(|(id, p)| Some((id.clone(), WeekLimit { percent: p.as_i64().filter(|p| (1..=100).contains(p))?, until: None })));
        Limits { week: week.collect(), ..Limits::default() }
    }

    pub fn week_percent(&self, account: &str, now: f64) -> i64 {
        self.week.get(account).filter(|l| l.until.is_none_or(|u| now < u)).map_or(SWITCH_AT, |l| l.percent.clamp(0, 100))
    }

    /// Den Stand so umrechnen, dass die Wochengrenze auf [`SWITCH_AT`] fällt: ab dort ist das
    /// Konto fällig und kein Ziel mehr (`WEEK_ROOM` liegt ebenfalls bei 90).
    pub fn apply(&self, account: &str, s: Standing, now: f64) -> Standing {
        let week = match self.week_percent(account, now) {
            0 => Some(100),
            limit => s.week.map(|p| p * SWITCH_AT / limit),
        };
        Standing { week, ..s }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn week(p: i64) -> Standing {
        Standing { session: Some(10), week: Some(p), week_resets_at: Some(1_800_000_000) }
    }

    #[test]
    fn a_limit_ends_by_itself_and_then_the_default_counts() {
        let l = Limits::read(Some(&json!({"week": {"uke": {"percent": 0, "until": 100.0}, "a2": {"percent": 100}}})), &Map::new());
        assert_eq!((l.week_percent("uke", 99.0), l.week_percent("uke", 100.0), l.week_percent("a2", 1e9), l.week_percent("main", 0.0)), (0, 90, 100, 90));
        assert_eq!((l.max_workers, l.per_account), (MAX_WORKERS, PER_ACCOUNT));
    }

    #[test]
    fn a_blocked_account_has_no_room_even_right_after_its_reset() {
        let l = Limits::read(Some(&json!({"week": {"uke": {"percent": 0}}})), &Map::new());
        assert!(!l.apply("uke", week(0), 0.0).has_room());
        assert!(!l.apply("uke", Standing::default(), 0.0).has_room(), "auch bei unbekanntem Stand");
    }

    #[test]
    fn the_limit_is_the_switch_point_of_the_week() {
        let l = Limits::read(Some(&json!({"week": {"a": {"percent": 70}, "b": {"percent": 95}}})), &Map::new());
        assert!(!l.apply("a", week(70), 0.0).has_room() && l.apply("a", week(69), 0.0).has_room());
        assert!(!l.apply("b", week(95), 0.0).has_room() && l.apply("b", week(92), 0.0).has_room());
        assert_eq!(l.apply("c", week(92), 0.0), week(92));
    }

    #[test]
    fn without_the_file_the_old_setting_still_counts() {
        let old = json!({"worker_week_limit": {"uke": 1, "a2": 100, "x": "viel", "y": 0}});
        let l = Limits::read(None, old.as_object().unwrap());
        assert_eq!((l.week_percent("uke", 0.0), l.week_percent("a2", 0.0), l.week_percent("x", 0.0), l.week_percent("y", 0.0)), (1, 100, 90, 90));
    }
}
