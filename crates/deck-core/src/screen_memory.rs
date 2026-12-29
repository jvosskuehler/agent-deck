//! Wo die Agentenfenster je Monitorsatz liegen, und wohin sie nach einem Wechsel gehören
//! (KVM, Dock, Aufwachen).
//!
//! Fällt ein Monitor weg, minimiert Windows dessen Fenster oder schiebt sie übereinander;
//! kommt er wieder, liegen sie irgendwo. Darum merkt sich das Deck laufend die Lage
//! ([`ScreenMemory::record`]) und legt nach einem Wechsel nach ihr ([`plan`]).
//!
//! Ein Wechsel kommt in Stufen (gemessen 29.12.2026: bis zu 3 s lang falsche Flächen).
//! Gelegt wird erst, wenn die Monitore [`CALM_S`] lang gleich bleiben, und gemerkt erst
//! wieder [`QUIET_S`] danach: sonst überschriebe der Zwischenstand die gute Lage.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::arrange::{self, Rect, Screen, max_cols_for, tile_grid};

pub const FILE: &str = "screen_places.json";
/// So lange müssen die Monitore gleich bleiben, bevor gelegt wird (s).
pub const CALM_S: f64 = 2.0;
/// So lange nach einem Wechsel wird keine Lage gemerkt (s).
pub const QUIET_S: f64 = 6.0;
/// Abstand zweier Messungen (s). Gemerkt wird eine Lage erst bei der nächsten Messung.
pub const MEASURE_S: f64 = 2.0;
/// So viele Monitorsätze werden gemerkt, der am längsten unbenutzte fällt heraus.
const MAX_SETS: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Shown {
    Open,
    Minimized,
    Maximized,
}

/// Platz eines Fensters; minimiert oder maximiert der, an den es zurückkehrt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    pub rect: Rect,
    pub shown: Shown,
    /// Ohne den Schatten von Windows gemessen (im Raster). Mit Schatten ist der sichtbare
    /// Rahmen 1 px größer: wer das mischt, lässt das Fenster je Wechsel wachsen.
    #[serde(default)]
    pub flat: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Layout {
    pub places: BTreeMap<String, Place>,
    /// Lagen die Agenten frei, also von keinem fremden Fenster verdeckt?
    pub front: bool,
}

/// Was der Host nach einem Blick auf die Monitore tun soll.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Nothing,
    /// Jetzt messen und [`ScreenMemory::record`] rufen.
    Measure,
    /// Gleiche Monitore, neue Auflösung oder Skalierung: Blöcke nachkacheln.
    Retile,
    /// Der Wechsel ist durch: nach [`plan`] legen. `source` ist die bekannte Lage dieses
    /// Monitorsatzes, sonst was von `before` noch gilt ([`carried`]).
    Arrange { source: Layout, before: Layout },
}

#[derive(Debug, Default)]
pub struct ScreenMemory {
    /// Lage je Monitorsatz, der zuletzt benutzte hinten.
    known: Vec<(String, Layout)>,
    /// Zuletzt gemerkte Lage und die Monitore, auf denen sie galt.
    last: Layout,
    last_on: Vec<Screen>,
    fresh: Option<Layout>,
    /// Monitore beim letzten Blick und seit wann sie so sind.
    seen: Vec<Screen>,
    since: f64,
    /// Monitorsatz, für den zuletzt gelegt wurde, und wie viele Monitore er hat.
    settled: Option<(String, usize)>,
    /// Seit dem letzten Legen kam oder ging ein Monitor.
    swapped: bool,
    quiet_until: f64,
    measured: f64,
}

/// Ein Monitorsatz heißt nach seinen Flächen, nicht nach den Gerätenamen: `\\.\DISPLAY2`
/// kann nach dem Umschalten ein anderer Monitor sein.
fn key(screens: &[Screen]) -> String {
    let mut parts: Vec<String> =
        screens.iter().map(|(_, (l, t, r, b), s)| format!("{l},{t},{r},{b}@{:.0}", s * 100.0)).collect();
    parts.sort();
    parts.join(" ")
}

impl ScreenMemory {
    pub fn load(v: Option<&Value>) -> ScreenMemory {
        let known: Vec<(String, Layout)> = v.and_then(|v| serde_json::from_value(v.get("sets")?.clone()).ok()).unwrap_or_default();
        ScreenMemory { known, ..ScreenMemory::default() }
    }

    pub fn to_json(&self) -> Value {
        serde_json::json!({ "sets": self.known })
    }

    pub fn look(&mut self, now: f64, screens: &[Screen]) -> Step {
        // Beim Umschalten gibt es Augenblicke ganz ohne Monitor.
        if screens.is_empty() {
            return Step::Nothing;
        }
        if self.seen.is_empty() {
            self.seen = screens.to_vec();
            self.since = now;
            self.settled = Some((key(screens), screens.len()));
            return Step::Nothing;
        }
        if key(&self.seen) != key(screens) {
            let resized = arrange::resized_in_place(&self.seen, screens);
            self.swapped |= !resized;
            self.seen = screens.to_vec();
            self.since = now;
            self.fresh = None;
            return if resized && !self.swapped { Step::Retile } else { Step::Nothing };
        }
        self.seen = screens.to_vec();
        if now - self.since < CALM_S {
            return Step::Nothing;
        }
        let (k, n) = (key(screens), screens.len());
        if self.settled.as_ref().is_none_or(|(s, _)| *s != k) {
            let more = self.settled.as_ref().is_some_and(|(_, before)| n > *before);
            let swapped = std::mem::take(&mut self.swapped);
            self.settled = Some((k.clone(), n));
            self.quiet_until = now + QUIET_S;
            let known = self.known.iter().find(|(s, _)| *s == k).map(|(_, l)| l.clone());
            // Ein nie gesehener Satz mit mehr Monitoren: niemand weiß, wohin damit.
            if known.is_none() && (more || !swapped) {
                return Step::Nothing;
            }
            let source = known.unwrap_or_else(|| carried(&self.last, &self.last_on, screens));
            return Step::Arrange { source, before: self.last.clone() };
        }
        // Kurz weg und gleich wieder da: Windows hat trotzdem umgeräumt.
        if std::mem::take(&mut self.swapped) {
            self.quiet_until = now + QUIET_S;
            let known = self.known.iter().find(|(s, _)| *s == k).map(|(_, l)| l.clone());
            return known.map_or(Step::Nothing, |l| Step::Arrange { source: l, before: self.last.clone() });
        }
        if now < self.quiet_until || now - self.measured < MEASURE_S {
            return Step::Nothing;
        }
        self.measured = now;
        Step::Measure
    }

    /// Eine Messung auf den Monitoren `screens` aufnehmen. `true` = die gemerkte Lage hat
    /// sich geändert (speichern). Gemerkt wird die vorige Messung: die neueste könnte
    /// schon das Umräumen von Windows zeigen.
    pub fn record(&mut self, screens: &[Screen], mut now: Layout) -> bool {
        let k = key(screens);
        // Ein verstecktes Fenster behält den Platz, an dem es hier zuletzt offen lag: was
        // Windows sich dafür merkt, kann noch vom anderen Monitorsatz stammen.
        if let Some((_, l)) = self.known.iter().find(|(s, _)| *s == k) {
            for (slot, p) in now.places.iter_mut().filter(|(_, p)| p.shown != Shown::Open) {
                if let Some(old) = l.places.get(slot) {
                    (p.rect, p.flat) = (old.rect, old.flat);
                }
            }
        }
        if k != key(&self.seen) || self.settled.as_ref().is_none_or(|(s, _)| *s != k) {
            self.fresh = None;
            return false;
        }
        let Some(done) = self.fresh.replace(now).filter(|l| !l.places.is_empty()) else { return false };
        self.last = done.clone();
        self.last_on = screens.to_vec();
        if self.known.last().is_some_and(|(s, l)| *s == k && *l == done) {
            return false;
        }
        self.known.retain(|(s, _)| *s != k);
        self.known.push((k, done));
        let extra = self.known.len().saturating_sub(MAX_SETS);
        self.known.drain(..extra);
        true
    }
}

/// Ein Ziel aus [`plan`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Target {
    /// Genau dorthin, wo es lag.
    Back(Place),
    /// In diese Zelle des Rasters, auf einem Monitor mit dieser Skalierung.
    Cell(Rect, f64),
}

fn screen_of(r: Rect, screens: &[Screen]) -> Option<usize> {
    let (x, y) = (r.0 + r.2 / 2, r.1 + r.3 / 2);
    screens.iter().position(|(_, (l, t, right, b), _)| (*l..*right).contains(&x) && (*t..*b).contains(&y))
}

/// Die Plätze aus `l`, deren Monitor noch da ist, dorthin mitgenommen, wo er jetzt liegt.
/// Derselbe Monitor heißt gleiche Größe und Skalierung, nie gleiche Lage: fällt der
/// Hauptmonitor weg, rückt ein anderer auf 0,0.
fn carried(l: &Layout, was: &[Screen], now: &[Screen]) -> Layout {
    let same = |a: &Screen, b: &Screen| {
        let size = |s: &Screen| (s.1.2 - s.1.0, s.1.3 - s.1.1);
        size(a) == size(b) && (a.2 - b.2).abs() < 0.001
    };
    let mut free: Vec<&Screen> = now.iter().collect();
    let mut shift: Vec<Option<(i64, i64)>> = Vec::new();
    for w in was {
        let hit = free.iter().position(|n| same(w, n) && n.1 == w.1).or_else(|| free.iter().position(|n| same(w, n)));
        shift.push(hit.map(|i| free.remove(i)).map(|n| (n.1.0 - w.1.0, n.1.1 - w.1.1)));
    }
    let places = l.places.iter().filter_map(|(s, p)| {
        let (dx, dy) = shift[screen_of(p.rect, was)?]?;
        let (x, y, w, h) = p.rect;
        Some((s.clone(), Place { rect: (x + dx, y + dy, w, h), ..*p }))
    });
    Layout { places: places.collect(), front: l.front }
}

/// Wohin die Fenster `open` auf den Monitoren `screens` gehören, nach der Lage `source`. Hat ein Monitor noch genau die Fenster von damals, bekommt jedes seinen Platz; sonst
/// (Agent zu, Agent neu) werden seine Fenster gekachelt, in der Reihenfolge von damals,
/// Neue hinten. Neue kommen auf den Monitor mit den meisten Agenten. Wer gerade minimiert ist
/// (`hidden`), hält seinen Platz frei.
pub fn plan(open: &[String], hidden: &[String], source: &Layout, before: &Layout, screens: &[Screen]) -> Vec<(String, Target)> {
    let mut homes: Vec<Vec<(String, Rect)>> = vec![Vec::new(); screens.len()];
    let mut strays: Vec<String> = Vec::new();
    for slot in open {
        match source.places.get(slot).and_then(|p| Some((screen_of(p.rect, screens)?, p.rect))) {
            Some((i, r)) => homes[i].push((slot.clone(), r)),
            None => strays.push(slot.clone()),
        }
    }
    let main = screens.iter().position(|(_, (l, t, r, b), _)| (*l..*r).contains(&0) && (*t..*b).contains(&0)).unwrap_or(0);
    let most = (0..screens.len()).max_by_key(|i| (homes[*i].len(), *i == main));
    let lay = |slots: &[String]| -> Vec<(String, Rect)> {
        slots.iter().filter_map(|s| before.places.get(s).map(|p| (s.clone(), p.rect))).collect()
    };
    let mut late: Vec<String> = arrange::grid_order(&lay(&strays));
    strays.sort_by_key(|s| crate::wt::split_slot(s));
    late.extend(strays.into_iter().filter(|s| !late.contains(s)).collect::<Vec<_>>());

    let mut out = Vec::new();
    for (i, home) in homes.iter().enumerate() {
        let new: &[String] = if Some(i) == most { &late } else { &[] };
        let here: BTreeSet<&String> = home.iter().map(|(s, _)| s).collect();
        let then: BTreeSet<&String> = source
            .places
            .iter()
            .filter(|(s, p)| p.shown != Shown::Minimized && !hidden.contains(s) && screen_of(p.rect, screens) == Some(i))
            .map(|(s, _)| s)
            .collect();
        if new.is_empty() && then.is_subset(&here) {
            out.extend(here.into_iter().map(|s| (s.clone(), Target::Back(source.places[s]))));
            continue;
        }
        let mut order = arrange::grid_order(home);
        order.extend(new.iter().cloned());
        let (_, area, scale) = &screens[i];
        let cells = tile_grid(order.len() as i64, *area, max_cols_for(area.2 - area.0, *scale));
        out.extend(order.into_iter().zip(cells).map(|(s, c)| (s, Target::Cell(c, *scale))));
    }
    out
}

#[cfg(test)]
#[path = "screen_memory_tests.rs"]
mod tests;
