//! Druck auf Marke, Karte oder Griff der Standby-Ablage: Klick, Doppelklick oder Ziehen.
//!
//! Ein Klick auf eine ruhende Marke öffnet ihre Seite, ein Klick auf die Karte zeigt den
//! Chat daneben ([`crate::standby_hover::card_clicked`]), ein Doppelklick holt ihn zurück.
//! Ein Druck wird erst zum Ziehen, wenn der Zeiger sich [`DRAG_SLOP`] weit bewegt hat.
//! Vorher zieht nichts, damit der erste Klick eines Doppelklicks kein Abbild aufblitzen
//! lässt und kein Fenster ins Raster holt. Doppelklick zählt wie bei Windows: zweiter
//! Druck auf denselben Slot innerhalb der Doppelklickzeit und nah an der Stelle des ersten.

use crate::dock::Area;
use crate::standby::{MARKS_REACH, Side, edge_distance};

/// So weit (CSS-Pixel) muss der Zeiger bei gedrückter Taste wandern, bis gezogen wird.
pub const DRAG_SLOP: f64 = 6.0;

/// Gilt ein Druck bei `x` auf der Seite `side` der Karte (weiter innen als die Marken)?
/// Marke und Karte schicken denselben Befehl; unterschieden wird nach dem Abstand zur Kante.
pub fn on_card(work: Area, side: Side, x: i32, scale: f64) -> bool {
    edge_distance(work, side, x) >= (MARKS_REACH * scale).round() as i32
}

/// Was aus einem Druck bis jetzt geworden ist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
    /// Taste noch unten, Zeiger kaum bewegt.
    Holding,
    Drag,
    /// Losgelassen, ohne zu ziehen.
    Click,
}

/// Ein Takt während des Drucks: `from` ist die Stelle des Drucks, `pointer` die jetzige.
pub fn press_step(from: (i32, i32), pointer: (i32, i32), down: bool, scale: f64) -> Press {
    let slop = (DRAG_SLOP * scale).round() as i64;
    let (dx, dy) = (i64::from(pointer.0 - from.0), i64::from(pointer.1 - from.1));
    if dx * dx + dy * dy > slop * slop {
        Press::Drag
    } else if down {
        Press::Holding
    } else {
        Press::Click
    }
}

/// Ein Druck, der zum Doppelklick gehören kann: Slot, Zeitpunkt (s), Stelle (Bildschirmpixel).
#[derive(Debug, Clone, PartialEq)]
pub struct Tap {
    pub slot: String,
    pub at: f64,
    pub pos: (i32, i32),
}

/// Doppelklick-Regel von Windows: Zeit (s) und Rechteck (Pixel, ganze Breite und Höhe).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DoubleRule {
    pub max_s: f64,
    pub width: i32,
    pub height: i32,
}

impl Default for DoubleRule {
    /// Vorgaben von Windows (500 ms, 4 × 4 Pixel).
    fn default() -> Self {
        DoubleRule { max_s: 0.5, width: 4, height: 4 }
    }
}

/// Ist `next` der zweite Druck eines Doppelklicks nach `prev`?
pub fn is_double(prev: Option<&Tap>, next: &Tap, rule: DoubleRule) -> bool {
    prev.is_some_and(|p| {
        let dt = next.at - p.at;
        p.slot == next.slot
            && (0.0..=rule.max_s).contains(&dt)
            && (next.pos.0 - p.pos.0).abs() <= rule.width / 2
            && (next.pos.1 - p.pos.1).abs() <= rule.height / 2
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tap(slot: &str, at: f64, pos: (i32, i32)) -> Tap {
        Tap { slot: slot.into(), at, pos }
    }

    #[test]
    fn a_press_becomes_a_drag_only_after_the_pointer_wandered_past_the_slop() {
        assert_eq!(press_step((100, 100), (104, 103), true, 1.0), Press::Holding);
        assert_eq!(press_step((100, 100), (107, 100), true, 1.0), Press::Drag);
        assert_eq!(press_step((100, 100), (107, 100), true, 1.5), Press::Holding, "bei 150 % sind es 9 Pixel");
    }

    #[test]
    fn letting_go_without_wandering_is_a_click_and_never_a_drag() {
        assert_eq!(press_step((100, 100), (102, 101), false, 1.0), Press::Click);
        assert_eq!(press_step((100, 100), (130, 100), false, 1.0), Press::Drag, "schnell gezogen und losgelassen bleibt Ziehen");
    }

    #[test]
    fn a_press_close_to_the_edge_is_on_the_mark_further_in_on_the_card() {
        let work = Area::new(0, 0, 1280, 752);
        assert!(!on_card(work, Side::Left, 6, 1.0));
        assert!(on_card(work, Side::Left, 200, 1.0));
        assert!(!on_card(work, Side::Right, 1270, 1.0));
        assert!(on_card(work, Side::Right, 1080, 1.0));
        assert!(!on_card(work, Side::Left, 40, 1.5), "bei 150 % reichen die Marken weiter");
    }

    #[test]
    fn two_presses_on_the_same_chat_within_the_windows_time_and_rectangle_are_a_double_click() {
        let rule = DoubleRule::default();
        let first = tap("A3", 10.0, (5, 500));
        assert!(is_double(Some(&first), &tap("A3", 10.3, (6, 501)), rule));
        assert!(!is_double(Some(&first), &tap("A3", 10.6, (5, 500)), rule), "zu langsam");
        assert!(!is_double(Some(&first), &tap("A3", 10.2, (12, 500)), rule), "zu weit weg");
        assert!(!is_double(Some(&first), &tap("A4", 10.2, (5, 500)), rule), "anderer Chat");
        assert!(!is_double(None, &first, rule));
    }
}
