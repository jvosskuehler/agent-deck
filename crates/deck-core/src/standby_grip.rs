//! Griff oben mittig am Agentenfenster, an dem man es in die Ablage zieht.
//!
//! Er erscheint erst, wenn der Zeiger in der Griffzone ruht ([`GRIP_DWELL_S`]): wer zur
//! Titelleiste oder zu den Tabs fährt, kreuzt die Zone ständig. Ruhen heißt, der Zeiger
//! bleibt innerhalb von [`GRIP_SLIP`] um die Stelle, an der die Frist begann. Liegt ein
//! Fenster des Decks (Panel, Tooltip, Kontenliste, Dialog) über dem Zeiger oder über der
//! Kapsel, gibt es keinen Griff: er läge sonst auf dem Panel.

use crate::dock::Area;

/// Zone oben mittig, in der der Griff erscheint (CSS-Pixel), und die Kapsel selbst.
pub const GRIP_ZONE_W: f64 = 200.0;
pub const GRIP_ZONE_H: f64 = 30.0;
pub const GRIP_W: f64 = 84.0;
pub const GRIP_H: f64 = 5.0;
pub const GRIP_TOP: f64 = 12.0;
/// So lange muss der Zeiger in der Griffzone ruhen, bis der Griff kommt (s). Länger als
/// das Ausfahren der Ablage: die Titelleiste wird viel öfter nur überquert als der Rand.
pub const GRIP_DWELL_S: f64 = 0.7;
/// So weit (CSS-Pixel) darf der Zeiger beim Ruhen wandern; weiter beginnt die Frist neu.
pub const GRIP_SLIP: f64 = 8.0;

fn px(css: f64, scale: f64) -> i32 {
    (css * scale).round() as i32
}

/// Zone oben mittig an einem Fenster, in der der Griff erscheint.
pub fn grip_zone(win: Area, scale: f64) -> Area {
    let c = (win.left + win.right) / 2;
    let half = px(GRIP_ZONE_W, scale) / 2;
    Area::new(c - half, win.top, c + half, win.top + px(GRIP_ZONE_H, scale))
}

/// Fläche der gezeichneten Kapsel samt ihrem Hof (4 px).
pub fn pill_area(win: Area, scale: f64) -> Area {
    let c = (win.left + win.right) / 2;
    let (half, hof) = (px(GRIP_W, scale) / 2, px(4.0, scale));
    let top = win.top + px(GRIP_TOP, scale);
    Area::new(c - half - hof, top - hof, c + half + hof, top + px(GRIP_H, scale) + hof)
}

fn overlaps(a: Area, b: Area) -> bool {
    a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom
}

/// Verdeckt ein Fenster des Decks den Zeiger oder die Kapsel am Fenster `win`?
pub fn grip_covered(win: Area, pointer: (i32, i32), covers: &[Area], scale: f64) -> bool {
    let pill = pill_area(win, scale);
    covers.iter().any(|c| c.contains(pointer.0, pointer.1, 0) || overlaps(*c, pill))
}

/// Wie lange der Zeiger schon in welcher Griffzone ruht.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GripRest {
    pub slot: Option<String>,
    anchor: (i32, i32),
    since: f64,
    /// Die Frist ist um: der Griff ist zu sehen, bis der Zeiger die Zone verlässt.
    pub shown: bool,
}

/// Ein Schritt: `under` ist der Slot, in dessen freier Griffzone der Zeiger steht.
pub fn grip_step(prev: &GripRest, under: Option<&str>, pointer: (i32, i32), now: f64, scale: f64) -> GripRest {
    let Some(slot) = under else { return GripRest::default() };
    if prev.slot.as_deref() == Some(slot) {
        if prev.shown {
            return prev.clone();
        }
        let slip = i64::from(px(GRIP_SLIP, scale));
        let (dx, dy) = (i64::from(pointer.0 - prev.anchor.0), i64::from(pointer.1 - prev.anchor.1));
        if dx * dx + dy * dy <= slip * slip {
            return GripRest { shown: now - prev.since >= GRIP_DWELL_S, ..prev.clone() };
        }
    }
    GripRest { slot: Some(slot.to_string()), anchor: pointer, since: now, shown: false }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIN: Area = Area::new(0, 0, 960, 540);

    fn rest(under: Option<&str>, path: &[((i32, i32), f64)]) -> GripRest {
        path.iter().fold(GripRest::default(), |g, (p, t)| grip_step(&g, under, *p, *t, 1.0))
    }

    #[test]
    fn the_grip_comes_only_after_the_pointer_rested_in_its_zone() {
        let g = rest(Some("A2"), &[((480, 10), 0.0), ((482, 11), GRIP_DWELL_S - 0.05)]);
        assert!(!g.shown, "kurz vor der Frist noch nicht");
        let g = grip_step(&g, Some("A2"), (483, 12), GRIP_DWELL_S + 0.01, 1.0);
        assert!(g.shown);
        assert!(grip_step(&g, Some("A2"), (560, 20), 5.0, 1.0).shown, "gezeigt bleibt er, solange der Zeiger in der Zone ist");
    }

    #[test]
    fn passing_through_the_zone_shows_no_grip() {
        let path: Vec<((i32, i32), f64)> = (0..20).map(|i| ((390 + i * 10, 12), f64::from(i) * 0.04)).collect();
        assert!(!rest(Some("A2"), &path).shown, "800 ms unterwegs, aber nie geruht");
        assert_eq!(grip_step(&rest(Some("A2"), &path), None, (700, 300), 1.0, 1.0), GripRest::default());
    }

    #[test]
    fn another_window_starts_the_wait_over() {
        let g = rest(Some("A2"), &[((480, 10), 0.0)]);
        let g = grip_step(&g, Some("A3"), (480, 10), 0.6, 1.0);
        assert!(!grip_step(&g, Some("A3"), (480, 10), 1.0, 1.0).shown);
    }

    #[test]
    fn a_deck_window_over_the_pointer_or_the_pill_hides_the_grip() {
        let panel = Area::new(300, 0, 700, 400);
        assert!(grip_covered(WIN, (480, 12), &[panel], 1.0), "Panel über der Titelleiste");
        assert!(grip_covered(WIN, (430, 25), &[Area::new(500, 0, 900, 300)], 1.0), "Panel über der Kapsel, Zeiger daneben");
        assert!(!grip_covered(WIN, (480, 12), &[Area::new(1000, 0, 1400, 400)], 1.0));
        assert!(!grip_covered(WIN, (480, 12), &[], 1.0));
    }

    #[test]
    fn the_grip_is_smaller_than_the_panel_capsule_but_easy_to_hit() {
        let z = grip_zone(WIN, 1.0);
        assert_eq!((z.width(), z.height()), (200, 30));
        let p = pill_area(WIN, 1.5);
        assert_eq!((p.width(), p.height()), (126 + 12, 8 + 12));
    }
}
