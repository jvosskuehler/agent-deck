//! Ein- und Ausklappen des Panels: wie es gleitet und wo es gerade steht.
//!
//! Zwei Arten ([`Motion`]): Liegt hinter der Kante nichts, was man sehen könnte (kein
//! Nachbarmonitor, keine Taskleiste), fährt das ganze Fenster samt Schattenbild hinaus
//! ([`Motion::Move`]): der Inhalt gleitet mit, und je Bild ändern sich nur zwei
//! Fensterlagen. Sonst schiebt sich nur die Form über den stillstehenden Inhalt
//! ([`Motion::Wipe`]), damit das Panel nie auf dem Nachbarmonitor oder der Taskleiste
//! auftaucht.
//!
//! [`Slide`] ist der Zustand einer Bewegung: genau ein Ziel, ein neues Ziel gleitet vom
//! jetzigen Stand los, und nach Ablauf der Dauer steht es am Ziel, auch wenn dazwischen
//! kein Bild kam. So bleibt es nie halb offen stehen.

use crate::dock::{Area, Edge};
use crate::panel_skin::{CLOSE_MS, OPEN_MS, ease};

/// So lange blenden Tooltip und Kontenliste aus (`--motion-exit` in `base.css`); erst
/// danach wird ihr Fenster verborgen.
pub const FADE_OUT_MS: u64 = 90;
/// Luft nach dem Ausblenden, bevor das Fenster verschwindet: ein Bild mehr, als die
/// Oberfläche zum Zeichnen braucht.
pub const FADE_SLACK_MS: u64 = 30;

/// Wie das Panel ein- und ausklappt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Motion {
    /// Fenster und Schatten fahren gemeinsam über die Kante.
    Move,
    /// Nur die Form wandert, der Inhalt steht.
    Wipe,
}

fn overlap(a: Area, b: Area) -> Option<Area> {
    let r = Area::new(a.left.max(b.left), a.top.max(b.top), a.right.min(b.right), a.bottom.min(b.bottom));
    (r.left < r.right && r.top < r.bottom).then_some(r)
}

fn inside(a: Area, b: Area) -> bool {
    a.left >= b.left && a.top >= b.top && a.right <= b.right && a.bottom <= b.bottom
}

/// `Move`, wenn alles, was das Fenster auf seinem Weg hinter die Kante überstreicht und
/// auf irgendeinem Monitor zu sehen wäre, in der Arbeitsfläche `work` des Panels liegt.
pub fn motion(edge: Edge, rect: Area, work: Area, monitors: &[Area]) -> Motion {
    let (w, h) = (rect.width(), rect.height());
    let swept = match edge {
        Edge::Top => Area::new(rect.left, rect.top - h, rect.right, rect.bottom),
        Edge::Bottom => Area::new(rect.left, rect.top, rect.right, rect.bottom + h),
        Edge::Left => Area::new(rect.left - w, rect.top, rect.right, rect.bottom),
        Edge::Right => Area::new(rect.left, rect.top, rect.right + w, rect.bottom),
        Edge::Off => return Motion::Wipe,
    };
    let seen_outside = monitors.iter().filter_map(|m| overlap(swept, *m)).any(|part| !inside(part, work));
    if seen_outside { Motion::Wipe } else { Motion::Move }
}

/// Stand einer Ein- oder Ausklappbewegung. `closed`: 0 = ganz offen, 1 = ganz hinter der Kante.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Slide {
    pub closed: f64,
    run: Option<Run>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Run {
    from: f64,
    to: f64,
    t0: f64,
    ms: f64,
}

impl Slide {
    pub const fn closed() -> Slide {
        Slide { closed: 1.0, run: None }
    }

    pub fn moving(&self) -> bool {
        self.run.is_some()
    }

    /// Neues Ziel (0 offen, 1 zu) zur Zeit `now` (ms). Ohne `animate` steht es sofort da.
    /// Die Dauer schrumpft mit dem Rest des Wegs: wer mitten im Einklappen wieder
    /// aufklappt, wartet nicht die volle Zeit.
    pub fn aim(&mut self, to: f64, animate: bool, now: f64) {
        let way = (to - self.closed).abs();
        if animate && way > 1e-3 {
            let full = if to == 0.0 { OPEN_MS } else { CLOSE_MS };
            self.run = Some(Run { from: self.closed, to, t0: now, ms: full * way });
        } else {
            self.run = None;
            self.closed = to;
        }
    }

    /// Stand zur Zeit `now` (ms). Ist die Dauer um, steht es genau am Ziel.
    pub fn step(&mut self, now: f64) {
        let Some(r) = self.run else { return };
        let t = (now - r.t0) / r.ms.max(1.0);
        if t >= 1.0 {
            self.closed = r.to;
            self.run = None;
        } else {
            self.closed = r.from + (r.to - r.from) * ease(r.to == 0.0, t);
        }
    }

    /// Verschiebung bei `travel` (Weg bis ganz hinter die Kante, Bildschirmpixel).
    pub fn offset(&self, travel: (i32, i32)) -> (i32, i32) {
        ((f64::from(travel.0) * self.closed).round() as i32, (f64::from(travel.1) * self.closed).round() as i32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAIN: Area = Area::new(0, 0, 1920, 1200);
    const WORK: Area = Area::new(0, 0, 1920, 1140);
    const PANEL_TOP: Area = Area::new(600, 0, 1300, 340);

    #[test]
    fn with_nothing_beyond_the_edge_the_whole_window_slides() {
        assert_eq!(motion(Edge::Top, PANEL_TOP, WORK, &[MAIN]), Motion::Move);
        let right = Area::new(1220, 300, 1920, 700);
        assert_eq!(motion(Edge::Right, right, WORK, &[MAIN]), Motion::Move);
    }

    #[test]
    fn a_monitor_above_the_top_edge_keeps_the_content_still() {
        let above = Area::new(0, -1080, 1920, 0);
        assert_eq!(motion(Edge::Top, PANEL_TOP, WORK, &[MAIN, above]), Motion::Wipe);
        let elsewhere = Area::new(1920, 0, 3840, 1080);
        assert_eq!(motion(Edge::Top, PANEL_TOP, WORK, &[MAIN, elsewhere]), Motion::Move, "ein Monitor daneben stört nicht");
    }

    #[test]
    fn a_taskbar_at_the_docked_edge_keeps_the_content_still() {
        let bottom = Area::new(600, 800, 1300, 1140);
        assert_eq!(motion(Edge::Bottom, bottom, WORK, &[MAIN]), Motion::Wipe);
        let work_below_taskbar = Area::new(0, 48, 1920, 1200);
        let top = Area::new(600, 48, 1300, 388);
        assert_eq!(motion(Edge::Top, top, work_below_taskbar, &[MAIN]), Motion::Wipe);
    }

    #[test]
    fn a_floating_panel_never_slides() {
        assert_eq!(motion(Edge::Off, PANEL_TOP, WORK, &[MAIN]), Motion::Wipe);
    }

    #[test]
    fn a_docked_panel_starts_closed_and_slides_out_to_exactly_open() {
        let mut s = Slide::closed();
        s.aim(0.0, true, 0.0);
        s.step(60.0);
        assert!(s.closed > 0.0 && s.closed < 1.0, "unterwegs: {}", s.closed);
        s.step(OPEN_MS + 1.0);
        assert_eq!(s.closed, 0.0);
        assert!(!s.moving());
    }

    #[test]
    fn the_slide_lands_on_its_target_even_without_frames_in_between() {
        let mut s = Slide::closed();
        s.aim(0.0, true, 0.0);
        s.step(5000.0);
        assert_eq!(s.closed, 0.0, "ein später Takt springt ans Ziel, nicht dazwischen");
    }

    #[test]
    fn reopening_while_it_closes_continues_from_where_it_is_and_takes_only_the_rest() {
        let mut s = Slide::closed();
        s.aim(0.0, false, 0.0);
        s.aim(1.0, true, 0.0);
        s.step(120.0);
        let mid = s.closed;
        assert!(mid > 0.0 && mid < 1.0);
        s.aim(0.0, true, 120.0);
        s.step(121.0);
        assert!((s.closed - mid).abs() < 0.05, "kein Sprung: {mid} → {}", s.closed);
        s.step(120.0 + OPEN_MS * mid + 1.0);
        assert_eq!(s.closed, 0.0);
    }

    #[test]
    fn without_animation_the_panel_is_at_its_target_at_once() {
        let mut s = Slide::closed();
        s.aim(0.0, false, 0.0);
        assert_eq!(s.closed, 0.0);
        assert!(!s.moving());
    }

    #[test]
    fn the_offset_follows_the_closed_share_of_the_travel() {
        let mut s = Slide::closed();
        assert_eq!(s.offset((0, -340)), (0, -340));
        s.aim(0.0, false, 0.0);
        assert_eq!(s.offset((0, -340)), (0, 0));
    }
}
