//! Wann die offene Kontenliste von selbst zugeht. Sie hält das Panel offen; bliebe sie
//! stehen, wenn der Zeiger längst woanders ist, bliebe auch das Panel für immer offen.
//!
//! Zwei Regeln, die ein Takt mit der Zeigerposition füttert: Der Zeiger ist länger als
//! [`AWAY_MS`] weder im Panel noch im Fenster der Liste, oder die Maustaste geht
//! außerhalb von beidem herunter (ein Klick woandershin; das fängt auch den Fall, dass
//! die Liste den Tastaturfokus nicht bekommen hat und darum keinen Verlust bemerkt).

use crate::dock::Area;

/// So lange darf der Zeiger Panel und Liste verlassen, ohne dass sie zugeht (ms). Länger
/// als das Einklappen des Panels (320 ms): die Liste hat jemand mit einem Klick geöffnet.
pub const AWAY_MS: f64 = 1500.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WatchAction {
    Keep,
    Close,
}

/// Was ein Takt sieht.
#[derive(Debug, Clone, Copy)]
pub struct Glance {
    /// Monotone Uhr in Millisekunden.
    pub now: f64,
    /// Zeigerposition; `None` = nicht lesbar (dann ändert sich nichts).
    pub pointer: Option<(i32, i32)>,
    /// Fenster des Panels, wenn es sichtbar ist.
    pub panel: Option<Area>,
    /// Fenster der Liste.
    pub list: Area,
    /// Die primäre Maustaste ist gedrückt.
    pub pressed: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Watch {
    away_since: Option<f64>,
}

impl Watch {
    pub fn step(&mut self, g: Glance) -> WatchAction {
        let Some((x, y)) = g.pointer else { return WatchAction::Keep };
        let inside = g.list.contains(x, y, 0) || g.panel.is_some_and(|p| p.contains(x, y, 0));
        if inside {
            self.away_since = None;
            return WatchAction::Keep;
        }
        if g.pressed {
            return WatchAction::Close;
        }
        let since = *self.away_since.get_or_insert(g.now);
        if g.now - since >= AWAY_MS { WatchAction::Close } else { WatchAction::Keep }
    }
}

/// Bekommt nach dem Schließen das Fenster von vorher den Fokus zurück? Ja, solange er noch
/// beim Deck liegt: bei der Liste selbst oder beim Panel (ein Klick ins Panel aktiviert es,
/// sobald ein Fenster des Decks vorn ist, obwohl es sonst nie den Fokus nimmt). Hat ein
/// fremdes Fenster ihn, hat der Nutzer ihn dorthin gegeben. `0` = Besitzer unbekannt.
pub fn gives_focus_back(foreground_pid: Option<u32>, own_pid: u32) -> bool {
    foreground_pid.is_none_or(|pid| pid == own_pid)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn focus_returns_while_it_still_lies_with_the_deck() {
        assert!(gives_focus_back(Some(4711), 4711));
        assert!(gives_focus_back(None, 4711), "nach dem Verbergen ist kurz kein Fenster vorn");
    }

    #[test]
    fn focus_stays_where_the_user_put_it() {
        assert!(!gives_focus_back(Some(815), 4711));
        assert!(!gives_focus_back(Some(0), 4711), "unbekannter Besitzer gilt als fremd");
    }

    const PANEL: Area = Area::new(500, 0, 1350, 324);
    const LIST: Area = Area::new(496, 298, 1170, 526);

    fn glance(now: f64, pointer: (i32, i32), pressed: bool) -> Glance {
        Glance { now, pointer: Some(pointer), panel: Some(PANEL), list: LIST, pressed }
    }

    #[test]
    fn the_list_stays_while_the_pointer_is_in_the_panel_or_the_list() {
        let mut w = Watch::default();
        assert_eq!(w.step(glance(0.0, (600, 100), false)), WatchAction::Keep);
        assert_eq!(w.step(glance(60_000.0, (600, 400), true)), WatchAction::Keep);
    }

    #[test]
    fn a_short_trip_outside_does_not_close_it() {
        let mut w = Watch::default();
        assert_eq!(w.step(glance(0.0, (100, 900), false)), WatchAction::Keep);
        assert_eq!(w.step(glance(1400.0, (100, 900), false)), WatchAction::Keep);
        assert_eq!(w.step(glance(1450.0, (600, 400), false)), WatchAction::Keep);
        assert_eq!(w.step(glance(3000.0, (100, 900), false)), WatchAction::Keep, "die Frist beginnt neu");
    }

    #[test]
    fn it_closes_once_the_pointer_is_gone_for_good() {
        let mut w = Watch::default();
        w.step(glance(0.0, (100, 900), false));
        assert_eq!(w.step(glance(AWAY_MS, (100, 900), false)), WatchAction::Close);
    }

    #[test]
    fn a_press_anywhere_else_closes_it_at_once() {
        let mut w = Watch::default();
        assert_eq!(w.step(glance(0.0, (100, 900), true)), WatchAction::Close);
    }

    #[test]
    fn without_a_visible_panel_only_the_list_counts() {
        let mut w = Watch::default();
        let g = Glance { panel: None, ..glance(0.0, (600, 100), true) };
        assert_eq!(w.step(g), WatchAction::Close);
    }

    #[test]
    fn an_unreadable_pointer_changes_nothing() {
        let mut w = Watch::default();
        w.step(glance(0.0, (100, 900), false));
        let blind = Glance { pointer: None, ..glance(5000.0, (0, 0), true) };
        assert_eq!(w.step(blind), WatchAction::Keep);
    }
}
