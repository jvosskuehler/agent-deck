//! Standby-Ablage: Agentenfenster an den linken oder rechten Bildschirmrand weglegen.
//!
//! Links liegen Langläufer (der Agent arbeitet noch lange von selbst), rechts
//! Brachliegende (der Nutzer wartet auf jemanden). Ein weggelegtes Fenster ist versteckt,
//! der Agent läuft weiter. Am Rand steht je Agent eine Marke; in Ruhe schaut nur ihre
//! Innenkante heraus. Hier stehen der gemerkte Bestand, die Maße und die Regeln für
//! Zeiger und Ziehen; Fenster und Takt stehen in `app/src-tauri/src/standby/standby*.rs`.
//!
//! Maße in CSS-Pixeln, gerechnet wird in Bildschirmpixeln (`scale` des Monitors).

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::arrange::keep_order;
use crate::dock::Area;

pub use crate::standby_grip::{GRIP_H, GRIP_TOP, GRIP_W, GRIP_ZONE_H, GRIP_ZONE_W, grip_zone};
pub use crate::standby_hover::{Hover, card_area, hover_away, hover_step, wants_clicks};

/// Datei neben `wt_hosts.json`.
pub const FILE: &str = "standby.json";

pub const MARK_W: f64 = 22.0;
pub const MARK_H: f64 = 40.0;
pub const MARK_GAP: f64 = 5.0;
/// So weit schaut eine Marke in Ruhe heraus bzw. solange sie blinkt.
pub const REST_OUT: f64 = 5.0;
pub const BLINK_OUT: f64 = 12.0;
/// Der Zeiger löst das Ausfahren aus, wenn er so nah an der Kante ruht (`standby_hover`) …
pub const TRIGGER_X: f64 = 24.0;
/// … und höchstens so weit über oder unter der Markenspalte.
pub const TRIGGER_Y_PAD: f64 = 40.0;
/// Über den Marken selbst (Spaltenbreite mit Kulanz).
pub const MARKS_REACH: f64 = 30.0;
/// Ohne Karte bleiben die Marken draußen, solange der Zeiger so nah bleibt.
pub const HOLD_IDLE: f64 = 110.0;
/// Die Info-Karte beginnt so weit von der Kante und ist so breit und (höchstens) so hoch.
pub const CARD_X: f64 = 31.0;
pub const CARD_W: f64 = 344.0;
pub const CARD_HALF_H: f64 = 170.0;
/// Kulanz hinter Karte bzw. Vorschau, bevor alles wieder einfährt.
pub const HOLD_PAD: f64 = 30.0;
/// Vorschau des Chats neben der Karte: Abstand und Mindestbreite. Auf großen Bildschirmen
/// wächst sie mit der Arbeitsfläche ([`PEEK_SHARE_W`], [`PEEK_SHARE_H`]).
pub const PEEK_GAP: f64 = 14.0;
pub const PEEK_W: f64 = 480.0;
pub const PEEK_SHARE_W: f64 = 0.3;
pub const PEEK_SHARE_H: f64 = 0.7;
/// In diesem Randstreifen zählt Loslassen als Weglegen.
pub const ZONE_W: f64 = 156.0;
/// Ab hier gilt eine herausgezogene Marke als „zurück ins Raster“.
pub const PULL_OUT: f64 = 70.0;
/// Das Fenster hängt beim Ziehen so verkleinert am Zeiger bzw. dockt so an der Marke an.
pub const DRAG_SCALE: f64 = 0.5;
pub const DOCK_SCALE: f64 = 0.3;
/// Abstand des angedockten Abbilds von der Kante.
pub const DOCK_X: f64 = 40.0;
/// Höhe des Abbilds, wenn es in der Marke verschwindet bzw. aus ihr kommt (`mark_seed`).
pub const SEED_H: f64 = 56.0;

fn px(css: f64, scale: f64) -> i32 {
    (css * scale).round() as i32
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Side {
    Left,
    Right,
}

impl Side {
    pub const BOTH: [Side; 2] = [Side::Left, Side::Right];

    pub fn as_str(self) -> &'static str {
        match self {
            Side::Left => "left",
            Side::Right => "right",
        }
    }

    pub fn parse(s: &str) -> Option<Side> {
        match s {
            "left" => Some(Side::Left),
            "right" => Some(Side::Right),
            _ => None,
        }
    }

    pub fn other(self) -> Side {
        match self {
            Side::Left => Side::Right,
            Side::Right => Side::Left,
        }
    }
}

/// Sortierschlüssel eines Slots: erst die Nummer, dann der Buchstabe („A3“ vor „B7“ vor „A10“).
fn slot_key(slot: &str) -> (u32, String) {
    let digits: String = slot.chars().filter(char::is_ascii_digit).collect();
    (digits.parse().unwrap_or(u32::MAX), slot.to_string())
}

pub fn sort_slots(slots: &mut [String]) {
    slots.sort_by_key(|s| slot_key(s));
}

/// Was das Deck sich merkt: wer wo liegt, seit wann, und wessen Meldung schon gesehen ist.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Parked {
    #[serde(default)]
    pub left: Vec<String>,
    #[serde(default)]
    pub right: Vec<String>,
    /// Unix-Sekunden des Weglegens je Slot.
    #[serde(default)]
    pub since: BTreeMap<String, f64>,
    /// Slots, deren „fertig“ oder „Rückfrage“ der Nutzer schon angesehen hat.
    #[serde(default)]
    pub seen: BTreeSet<String>,
}

impl Parked {
    /// Unlesbar oder fehlend = nichts geparkt.
    pub fn load(v: Option<Value>) -> Parked {
        let mut p: Parked = v.and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
        p.right.retain(|s| !p.left.contains(s));
        sort_slots(&mut p.left);
        sort_slots(&mut p.right);
        p.left.dedup();
        p.right.dedup();
        p
    }

    pub fn list(&self, side: Side) -> &[String] {
        match side {
            Side::Left => &self.left,
            Side::Right => &self.right,
        }
    }

    pub fn side_of(&self, slot: &str) -> Option<Side> {
        Side::BOTH.into_iter().find(|s| self.list(*s).iter().any(|x| x == slot))
    }

    pub fn contains(&self, slot: &str) -> bool {
        self.side_of(slot).is_some()
    }

    pub fn all(&self) -> BTreeSet<String> {
        self.left.iter().chain(&self.right).cloned().collect()
    }

    /// Weglegen (oder auf die andere Seite umlegen). Die Liste bleibt nach Nummer sortiert.
    pub fn park(&mut self, slot: &str, side: Side, now: f64) {
        let moved = self.contains(slot);
        self.left.retain(|s| s != slot);
        self.right.retain(|s| s != slot);
        let list = match side {
            Side::Left => &mut self.left,
            Side::Right => &mut self.right,
        };
        list.push(slot.to_string());
        sort_slots(list);
        if !moved {
            self.since.insert(slot.to_string(), now);
            self.seen.remove(slot);
        }
    }

    /// Zurückholen. `true` = lag wirklich in der Ablage.
    pub fn unpark(&mut self, slot: &str) -> bool {
        let was = self.contains(slot);
        self.left.retain(|s| s != slot);
        self.right.retain(|s| s != slot);
        self.since.remove(slot);
        self.seen.remove(slot);
        was
    }

    /// Wer nicht mehr lebt, fliegt aus der Ablage. `true` = es hat sich etwas geändert.
    pub fn retain_alive(&mut self, alive: &BTreeSet<String>) -> bool {
        let gone: Vec<String> = self.all().into_iter().filter(|s| !alive.contains(s)).collect();
        for s in &gone {
            self.unpark(s);
        }
        !gone.is_empty()
    }

    /// Wo `slot` in der Spalte von `side` stünde, läge er dort (für den freien Platz beim Ziehen).
    pub fn index_with(&self, side: Side, slot: &str) -> usize {
        let mut all: Vec<String> = self.list(side).iter().filter(|s| *s != slot).cloned().collect();
        all.push(slot.to_string());
        sort_slots(&mut all);
        all.iter().position(|s| s == slot).unwrap_or(0)
    }
}

/// Die Markenspalte einer Seite mit `n` Marken: Anfang (y) und Höhe, mittig auf der Fläche.
pub fn column(work: Area, n: usize, scale: f64) -> (i32, i32) {
    let n = n as i32;
    let total = if n > 0 { n * px(MARK_H, scale) + (n - 1) * px(MARK_GAP, scale) } else { 0 };
    (work.top + (work.height() - total) / 2, total)
}

fn pitch(scale: f64) -> i32 {
    px(MARK_H, scale) + px(MARK_GAP, scale)
}

/// Oberkante der Marke `idx` in einer Spalte mit `n` Marken.
pub fn mark_top(work: Area, idx: usize, n: usize, scale: f64) -> i32 {
    column(work, n, scale).0 + idx as i32 * pitch(scale)
}

/// Mitte (y) der Marke `idx`.
pub fn mark_center(work: Area, idx: usize, n: usize, scale: f64) -> i32 {
    mark_top(work, idx, n, scale) + px(MARK_H, scale) / 2
}

/// Welche Marke liegt auf Höhe `y`? Die Lücken zählen zur nächsten Marke.
pub fn mark_at(work: Area, n: usize, scale: f64, y: i32) -> Option<usize> {
    let (y0, total) = column(work, n, scale);
    let pad = px(3.0, scale);
    if n == 0 || y < y0 - pad || y > y0 + total + pad {
        return None;
    }
    let i = (y - y0 + px(MARK_GAP, scale) / 2).max(0) / pitch(scale);
    Some((i as usize).min(n - 1))
}

/// Abstand des Zeigers von der Kante dieser Seite (kann negativ sein: jenseits der Fläche).
pub fn edge_distance(work: Area, side: Side, x: i32) -> i32 {
    match side {
        Side::Left => x - work.left,
        Side::Right => work.right - 1 - x,
    }
}

/// Woher ein gezogenes Fenster kommt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    Grid,
    Parked(Side),
}

/// Was Loslassen an dieser Stelle täte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// Weglegen auf dieser Seite.
    Park(Side),
    /// Zurück ins Raster, an diese Stelle der Reihenfolge.
    Insert(usize),
    /// Nichts ändert sich (zurück an den alten Platz bzw. in die Ablage).
    Stay,
}

/// Mittelpunktsabstand zum Quadrat.
fn dist_sq(a: Area, x: i32, y: i32) -> i64 {
    let (dx, dy) = (i64::from((a.left + a.right) / 2 - x), i64::from((a.top + a.bottom) / 2 - y));
    dx * dx + dy * dy
}

/// Ziel beim Ziehen. `cells` sind die Kacheln des Rasters MIT dem gezogenen Fenster
/// (aus der Ablage heraus also eine mehr als jetzt liegen). `home`: die Kachel, aus der ein
/// Fenster aus dem Raster kommt; ohne sie gibt es dort keinen Platz zum Umsortieren.
pub fn drop_target(from: Origin, pointer: (i32, i32), work: Area, scale: f64, cells: &[Area], home: Option<usize>) -> Target {
    let (x, y) = pointer;
    let zone = px(ZONE_W, scale);
    let in_zone = |side: Side| edge_distance(work, side, x) < zone;
    match from {
        Origin::Grid => {
            if let Some(side) = Side::BOTH.into_iter().find(|s| in_zone(*s)) {
                return Target::Park(side);
            }
            match (home, crate::grid_move::cell_under(cells, pointer)) {
                (Some(h), Some(i)) if i != h => Target::Insert(i),
                _ => Target::Stay,
            }
        }
        Origin::Parked(side) => {
            if in_zone(side.other()) {
                return Target::Park(side.other());
            }
            if edge_distance(work, side, x) <= px(PULL_OUT, scale) {
                return Target::Stay;
            }
            cells
                .iter()
                .enumerate()
                .min_by_key(|(_, c)| dist_sq(**c, x, y))
                .map_or(Target::Stay, |(i, _)| Target::Insert(i))
        }
    }
}

/// Die übrigen liegenden Fenster des Blocks in ihrer Reihenfolge auf dem Bildschirm: ohne
/// `slot` und ohne Geparkte, deren Fenster gerade nur für Vorschau oder Ziehen zu sehen ist
/// (sonst bekäme das Raster eine Kachel zu viel).
pub fn lying_others(rows: &[String], parked: &BTreeSet<String>, slot: &str) -> Vec<String> {
    let live: Vec<String> = rows.iter().filter(|s| *s != slot && !parked.contains(*s)).cloned().collect();
    keep_order(rows, &live, Some(slot))
}

/// Reihenfolge, wenn `slot` per Doppelklick oder Taste zurückkommt: hinter alle, die liegen.
pub fn back_last(others: &[String], slot: &str) -> Vec<String> {
    insert_at(others, slot, others.len())
}

/// Reihenfolge mit `slot` an Stelle `idx` (vorher entfernt, falls er schon darin steht).
pub fn insert_at(order: &[String], slot: &str, idx: usize) -> Vec<String> {
    let mut out: Vec<String> = order.iter().filter(|s| *s != slot).cloned().collect();
    out.insert(idx.min(out.len()), slot.to_string());
    out
}

/// Wo das verkleinerte Abbild beim Ziehen liegt: frei am Zeiger (der Griffpunkt oben
/// mittig), oder angedockt neben dem freien Platz der Marke.
pub fn thumb_rect(size: (i32, i32), pointer: (i32, i32), scale: f64) -> Area {
    let (w, h) = ((f64::from(size.0) * DRAG_SCALE).round() as i32, (f64::from(size.1) * DRAG_SCALE).round() as i32);
    let top = pointer.1 - px(12.0 * DRAG_SCALE, scale);
    Area::new(pointer.0 - w / 2, top, pointer.0 - w / 2 + w, top + h)
}

pub fn docked_rect(size: (i32, i32), work: Area, side: Side, center_y: i32, scale: f64) -> Area {
    let (w, h) = ((f64::from(size.0) * DOCK_SCALE).round() as i32, (f64::from(size.1) * DOCK_SCALE).round() as i32);
    let top = (center_y - h / 2).clamp(work.top, (work.bottom - h).max(work.top));
    let gap = px(DOCK_X, scale);
    match side {
        Side::Left => Area::new(work.left + gap, top, work.left + gap + w, top + h),
        Side::Right => Area::new(work.right - gap - w, top, work.right - gap, top + h),
    }
}

/// Fläche einer ganz ausgefahrenen Marke mit Mitte `center_y` (dorthin gleitet ein Abbild).
pub fn mark_area(work: Area, side: Side, center_y: i32, scale: f64) -> Area {
    let (w, half) = (px(MARK_W, scale), px(MARK_H, scale) / 2);
    match side {
        Side::Left => Area::new(work.left, center_y - half, work.left + w, center_y + half),
        Side::Right => Area::new(work.right - w, center_y - half, work.right, center_y + half),
    }
}

/// Wohin ein Abbild beim Weglegen schrumpft und woher es beim Zurückholen wächst: im
/// Seitenverhältnis des Fensters, [`SEED_H`] hoch, an der Kante auf Höhe der Marke. In die
/// schmale Marke selbst gezogen würde das Bild gestaucht.
pub fn mark_seed(size: (i32, i32), work: Area, side: Side, center_y: i32, scale: f64) -> Area {
    let h = px(SEED_H, scale);
    let w = if size.1 > 0 { (i64::from(h) * i64::from(size.0.max(1)) / i64::from(size.1)) as i32 } else { h };
    let w = w.clamp(px(MARK_W, scale), (work.width() / 4).max(px(MARK_W, scale)));
    let top = center_y - h / 2;
    match side {
        Side::Left => Area::new(work.left, top, work.left + w, top + h),
        Side::Right => Area::new(work.right - w, top, work.right, top + h),
    }
}

/// Größte Breite der Vorschau auf dieser Arbeitsfläche: [`PEEK_W`] oder ein Anteil der Fläche.
pub fn peek_width(work: Area, scale: f64) -> i32 {
    px(PEEK_W, scale).max((f64::from(work.width()) * PEEK_SHARE_W).round() as i32)
}

/// Wo die Vorschau des Chats neben der Karte liegt: so breit wie [`peek_width`], im
/// Seitenverhältnis des Fensters, höchstens [`PEEK_SHARE_H`] der Fläche hoch.
pub fn peek_rect(size: (i32, i32), work: Area, side: Side, center_y: i32, scale: f64) -> Area {
    let (sw, sh) = (i64::from(size.0.max(1)), i64::from(size.1.max(1)));
    let max_h = (f64::from(work.height()) * PEEK_SHARE_H).round() as i64;
    let mut w = i64::from(peek_width(work, scale));
    let mut h = w * sh / sw;
    if h > max_h {
        h = max_h;
        w = h * sw / sh;
    }
    let (w, h) = (w as i32, h as i32);
    let pad = px(14.0, scale);
    let top = (center_y - h / 2).clamp(work.top + pad, (work.bottom - h - pad).max(work.top + pad));
    let x = px(CARD_X + CARD_W + PEEK_GAP, scale);
    match side {
        Side::Left => Area::new(work.left + x, top, work.left + x + w, top + h),
        Side::Right => Area::new(work.right - x - w, top, work.right - x, top + h),
    }
}

#[cfg(test)]
#[path = "standby_tests.rs"]
mod tests;
