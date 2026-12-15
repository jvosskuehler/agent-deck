//! Zeiger am Rand der Standby-Ablage: wann die Marken ausfahren, welche Karte offen ist,
//! wann der Chat daneben erscheint und wann alles wieder einfährt.
//!
//! Ausgefahren wird erst, wenn der Zeiger kurz im Auslösestreifen ruht ([`DWELL_S`]): mit
//! mehreren Monitoren fährt er auf dem Weg zum Nachbarn ständig darüber. Ein Druck auf eine
//! Marke öffnet sofort ([`Hover::opened`]). Eingefahren wird erst nach einer Gnadenfrist
//! ([`LEAVE_S`]), damit ein Zeiger, der kurz über die Reichweite schießt, nichts zuklappt.
//! Ausgefahren wird immer die ganze Seite: eine Bewegung beim Öffnen statt einer je Marke,
//! an der der Zeiger entlangfährt. Zeigen zeigt nur die Karte; den Chat daneben gibt es erst
//! nach einem Klick auf die Karte ([`card_clicked`]). Er gehört zu dieser einen Karte und
//! geht, sobald der Zeiger die Fläche aus eigener Marke, Karte, Spalt und Vorschau verlässt
//! (nach [`LEAVE_S`]), in jede Richtung; dass die Seite noch offen ist, hält ihn nicht.

use crate::dock::Area;
use crate::standby::{
    BLINK_OUT, CARD_HALF_H, CARD_W, CARD_X, HOLD_IDLE, HOLD_PAD, MARK_H, MARKS_REACH, PEEK_GAP, Parked, REST_OUT, Side, TRIGGER_X,
    TRIGGER_Y_PAD, column, edge_distance, mark_at, mark_center, mark_top, peek_width,
};

/// Rand um Marke, Karte und Vorschau, in dem der Chat noch stehen bleibt (CSS-Pixel).
pub const CHAT_PAD: f64 = 12.0;

/// So lange muss der Zeiger im Auslösestreifen ruhen, bis die Marken ausfahren (s).
/// Ein Durchfahren zum Nachbarmonitor dauert in der VM unter 50 ms, eine Fahrt die Kante
/// entlang über die Spalte eines halben Dutzends Marken gut 200 ms.
pub const DWELL_S: f64 = 0.4;
/// So lange darf der Zeiger außer Reichweite sein, bevor alles einfährt (s).
pub const LEAVE_S: f64 = 0.25;

fn px(css: f64, scale: f64) -> i32 {
    (css * scale).round() as i32
}

/// Was der Zeiger am Rand gerade bewirkt. Zeiten in Sekunden eines beliebigen, stetigen Takts.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Hover {
    /// Auf dieser Seite sind die Marken ausgefahren.
    pub near: Option<Side>,
    /// Die Karte dieses Slots ist offen.
    pub peek: Option<String>,
    /// Die Karte wurde angeklickt: daneben steht der Chat.
    pub show: bool,
    /// Eingefahren, aber der Zeiger steht seit diesem Zeitpunkt im Auslösestreifen dieser Seite.
    pub arming: Option<(Side, f64)>,
    /// Ausgefahren, aber der Zeiger ist seit diesem Zeitpunkt außer Reichweite.
    pub leaving: Option<f64>,
    /// Bleibt zu, bis der Zeiger den Auslösestreifen verlassen hat ([`Hover::hushed`]).
    pub hush: bool,
    /// Wo der Chat neben der Karte steht; die App trägt es ein, sobald sie die Größe kennt.
    pub chat: Option<Area>,
}

impl Hover {
    /// Sofort offen mit der Karte von `slot` (Druck auf seine Marke).
    pub fn opened(side: Side, slot: &str) -> Hover {
        Hover { near: Some(side), peek: Some(slot.to_string()), ..Hover::default() }
    }

    /// Zu, und es bleibt zu, solange der Zeiger im Auslösestreifen steht: nach einem
    /// Doppelklick auf eine Marke ruht er genau dort, und die Seite ginge sonst gleich
    /// wieder auf.
    pub fn hushed() -> Hover {
        Hover { hush: true, ..Hover::default() }
    }
}

/// Fläche der Karte neben der Marke `idx` (grob: Rust kennt ihre Höhe nicht genau).
pub fn card_area(work: Area, side: Side, idx: usize, n: usize, scale: f64) -> Area {
    let c = mark_center(work, idx, n, scale);
    let (a, b) = (px(CARD_X, scale), px(CARD_X + CARD_W, scale));
    let h = px(CARD_HALF_H, scale);
    match side {
        Side::Left => Area::new(work.left + a, c - h, work.left + b, c + h),
        Side::Right => Area::new(work.right - b, c - h, work.right - a, c + h),
    }
}

/// Die Seite, in deren Auslösestreifen der Zeiger steht: nah an der Kante und auf Höhe
/// der Marken.
fn trigger_side(parked: &Parked, work: Area, scale: f64, (x, y): (i32, i32)) -> Option<Side> {
    if y < work.top || y >= work.bottom {
        return None;
    }
    Side::BOTH.into_iter().find(|side| {
        let list = parked.list(*side);
        let d = edge_distance(work, *side, x);
        let (y0, total) = column(work, list.len(), scale);
        let pad = px(TRIGGER_Y_PAD, scale);
        !list.is_empty() && d < px(TRIGGER_X, scale) && d >= -px(4.0, scale) && y >= y0 - pad && y <= y0 + total + pad
    })
}

/// Bleibt die offene Seite offen? Ihre Reichweite wächst mit dem, was gerade zu sehen ist.
fn in_reach(prev: &Hover, side: Side, work: Area, scale: f64, (x, y): (i32, i32)) -> bool {
    let reach = if prev.show {
        px(CARD_X + CARD_W + PEEK_GAP + HOLD_PAD, scale) + peek_width(work, scale)
    } else if prev.peek.is_some() {
        px(CARD_X + CARD_W + HOLD_PAD, scale)
    } else {
        px(HOLD_IDLE, scale)
    };
    let d = edge_distance(work, side, x);
    y >= work.top && y < work.bottom && d < reach && d >= -px(4.0, scale)
}

/// Karte der offenen Seite: die der Marke unter dem Zeiger. Zurück auf derselben Marke
/// bleibt ein angeklickter Chat stehen, auf einer anderen geht er.
fn aim(prev: &Hover, side: Side, parked: &Parked, work: Area, scale: f64, (x, y): (i32, i32)) -> Hover {
    let list = parked.list(side);
    let mut peek = prev.peek.clone().filter(|p| prev.near == Some(side) && list.contains(p));
    let mut show = prev.show && peek == prev.peek;
    if edge_distance(work, side, x) < px(MARKS_REACH, scale)
        && let Some(i) = mark_at(work, list.len(), scale, y)
        && peek.as_ref() != Some(&list[i])
    {
        peek = Some(list[i].clone());
        show = false;
    }
    let chat = prev.chat.filter(|_| show);
    Hover { near: Some(side), peek, show, chat, ..Hover::default() }
}

/// Die Fläche, die den angeklickten Chat hält: seine Marke, seine Karte, der Spalt und die
/// Vorschau, mit [`CHAT_PAD`] Rand. Steht die Vorschau noch nicht, gilt ihre Breite auf der
/// Höhe der Karte.
fn chat_zone(h: &Hover, side: Side, parked: &Parked, work: Area, scale: f64) -> Option<Area> {
    let list = parked.list(side);
    let i = h.peek.as_ref().and_then(|p| list.iter().position(|s| s == p))?;
    let card = card_area(work, side, i, list.len(), scale);
    let x = px(CARD_X + CARD_W + PEEK_GAP, scale) + peek_width(work, scale);
    let guess = match side {
        Side::Left => Area::new(work.left, card.top, work.left + x, card.bottom),
        Side::Right => Area::new(work.right - x, card.top, work.right, card.bottom),
    };
    let chat = h.chat.unwrap_or(guess);
    let mark_top = mark_top(work, i, list.len(), scale);
    let pad = px(CHAT_PAD, scale);
    let (left, right) = match side {
        Side::Left => (work.left, chat.right.max(card.right)),
        Side::Right => (chat.left.min(card.left), work.right),
    };
    let top = card.top.min(chat.top).min(mark_top);
    let bottom = card.bottom.max(chat.bottom).max(mark_top + px(MARK_H, scale));
    Some(Area::new(left - pad, top - pad, right + pad, bottom + pad))
}

/// Ein einfacher Klick auf die Karte von `slot`: der Chat erscheint daneben. Ohne offene
/// Seite und für den Chat, der schon daneben steht, tut er nichts (so bleibt ein
/// Doppelklick ein Doppelklick).
pub fn card_clicked(h: &Hover, side: Side, slot: &str) -> Option<Hover> {
    let fresh = h.near == Some(side) && !(h.show && h.peek.as_deref() == Some(slot));
    fresh.then(|| Hover { near: Some(side), peek: Some(slot.to_string()), show: true, ..Hover::default() })
}

/// Ein Schritt des Zeigers zur Zeit `now`.
pub fn hover_step(prev: &Hover, parked: &Parked, work: Area, scale: f64, pointer: (i32, i32), now: f64) -> Hover {
    if let Some(side) = prev.near
        && prev.show
        && let Some(zone) = chat_zone(prev, side, parked, work, scale)
    {
        if zone.contains(pointer.0, pointer.1, 0) {
            return aim(prev, side, parked, work, scale, pointer);
        }
        let since = prev.leaving.unwrap_or(now);
        if now - since < LEAVE_S {
            return Hover { leaving: Some(since), ..prev.clone() };
        }
        // Der Chat geht; die Seite bleibt nur, solange der Zeiger in ihrer Reichweite ist.
        let mut shut = Hover { show: false, chat: None, leaving: None, ..prev.clone() };
        if !in_reach(&shut, side, work, scale, pointer) {
            shut.near = None;
        }
        return side_step(&shut, parked, work, scale, pointer, now);
    }
    side_step(prev, parked, work, scale, pointer, now)
}

/// Seite auf oder zu, ohne Rücksicht auf einen angeklickten Chat.
fn side_step(prev: &Hover, parked: &Parked, work: Area, scale: f64, pointer: (i32, i32), now: f64) -> Hover {
    if let Some(side) = prev.near {
        if in_reach(prev, side, work, scale, pointer) {
            return aim(prev, side, parked, work, scale, pointer);
        }
        let since = prev.leaving.unwrap_or(now);
        if now - since < LEAVE_S {
            return Hover { leaving: Some(since), ..prev.clone() };
        }
    }
    let Some(side) = trigger_side(parked, work, scale, pointer) else { return Hover::default() };
    if prev.hush && prev.near.is_none() {
        return Hover::hushed();
    }
    let since = prev.arming.filter(|(s, _)| *s == side).map_or(now, |(_, t)| t);
    if now - since >= DWELL_S {
        return aim(&Hover::default(), side, parked, work, scale, pointer);
    }
    Hover { arming: Some((side, since)), ..Hover::default() }
}

/// Ein Schritt, in dem der Zeiger nicht zählt: er steht über einem Fenster des Decks
/// (Panel am selben Rand, Tooltip, Dialog). Offen läuft die Gnadenfrist, sonst bleibt zu.
pub fn hover_away(prev: &Hover, now: f64) -> Hover {
    if prev.near.is_some() {
        let since = prev.leaving.unwrap_or(now);
        if now - since < LEAVE_S {
            return Hover { leaving: Some(since), ..prev.clone() };
        }
    }
    Hover::default()
}

/// Soll die Bühne Klicks annehmen? Über den ausgefahrenen Marken und der Karte, und auf
/// einer eingefahrenen Seite genau auf dem Stück einer Marke, das herausschaut (ein Druck
/// dort öffnet sofort).
pub fn wants_clicks(h: &Hover, parked: &Parked, work: Area, scale: f64, pointer: (i32, i32), blinks: &dyn Fn(&str) -> bool) -> bool {
    let (x, y) = pointer;
    let resting = Side::BOTH.into_iter().filter(|s| h.near != Some(*s)).any(|side| {
        let list = parked.list(side);
        let d = edge_distance(work, side, x);
        mark_at(work, list.len(), scale, y).is_some_and(|i| {
            let top = mark_top(work, i, list.len(), scale);
            let out = if blinks(&list[i]) { BLINK_OUT } else { REST_OUT };
            d >= 0 && d < px(out, scale) && y >= top && y < top + px(MARK_H, scale)
        })
    });
    let Some(side) = h.near else { return resting };
    let list = parked.list(side);
    let d = edge_distance(work, side, x);
    let (y0, total) = column(work, list.len(), scale);
    let pad = px(6.0, scale);
    if resting || (d < px(MARKS_REACH, scale) && y >= y0 - pad && y <= y0 + total + pad) {
        return true;
    }
    h.peek
        .as_ref()
        .and_then(|p| list.iter().position(|s| s == p))
        .is_some_and(|i| card_area(work, side, i, list.len(), scale).contains(x, y, 0))
}

#[cfg(test)]
#[path = "standby_hover_tests.rs"]
mod tests;
