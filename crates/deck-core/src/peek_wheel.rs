//! Mausrad über der Vorschau eines weggelegten Chats: es scrollt dessen Fenster, und geht
//! die Vorschau zu, kommt das Fenster wieder ans Ende. Sonst stünde der Chat beim nächsten
//! Blick oder nach der Rückkehr ins Raster mitten in der Vergangenheit.

use crate::dock::Area;

/// Ein Rastschritt des Mausrads (`WHEEL_DELTA`).
pub const NOTCH: i32 = 120;

/// Was das Mausrad über einer offenen Vorschau bisher bewegt hat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PeekWheel {
    area: Area,
    /// Wie weit das Fenster über seinem Ende steht, in Rad-Einheiten (positiv = nach oben).
    up: i32,
}

impl PeekWheel {
    /// Für die Vorschau, die gerade auf `area` steht; ihr Fenster steht am Ende.
    pub const fn new(area: Area) -> PeekWheel {
        PeekWheel { area, up: 0 }
    }

    /// Ein Rad-Ereignis bei `at`: `true`, wenn es der Vorschau gehört (dann geht es an ihr
    /// Fenster statt an das Fenster unter der Maus).
    pub fn take(&mut self, at: (i32, i32), delta: i32) -> bool {
        if !self.area.contains(at.0, at.1, 0) {
            return false;
        }
        // Unter das Ende scrollt kein Terminal: was dort verpufft, zählt nicht.
        self.up = self.up.saturating_add(delta).max(0);
        true
    }

    /// Der Rad-Ausschlag, der das Fenster wieder ans Ende bringt (0 = steht schon dort).
    pub const fn back_to_end(&self) -> i32 {
        -self.up
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wheel() -> PeekWheel {
        PeekWheel::new(Area::new(100, 100, 500, 400))
    }

    #[test]
    fn the_wheel_over_the_preview_belongs_to_it_and_elsewhere_not() {
        let mut w = wheel();
        assert!(w.take((300, 200), NOTCH));
        assert!(!w.take((99, 200), NOTCH));
        assert!(!w.take((300, 400), NOTCH));
        assert_eq!(w.back_to_end(), -NOTCH);
    }

    #[test]
    fn closing_scrolls_back_down_by_what_was_scrolled_up() {
        let mut w = wheel();
        w.take((300, 200), 3 * NOTCH);
        w.take((300, 200), -NOTCH);
        assert_eq!(w.back_to_end(), -2 * NOTCH);
    }

    #[test]
    fn scrolling_down_at_the_end_does_nothing_and_is_not_undone_later() {
        let mut w = wheel();
        w.take((300, 200), -2 * NOTCH);
        w.take((300, 200), NOTCH);
        assert_eq!(w.back_to_end(), -NOTCH);
    }

    #[test]
    fn a_preview_that_was_not_scrolled_needs_nothing_on_closing() {
        assert_eq!(wheel().back_to_end(), 0);
    }
}
