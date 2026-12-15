//! Die Rechnung hinter den Vorschaubildern ([`crate::thumbs`]): wo ein Bild in einem
//! bestimmten Augenblick liegt. Kein Win32, damit sich jede Regel ohne Fenster prüfen lässt.
//!
//! Ein Bild steht still, hängt am Mauszeiger ([`Motion::Follow`]) oder gleitet an einen
//! Platz ([`Motion::Glide`]). Am Zeiger hängt es mit einem [`Grip`]: Größe und Versatz der
//! oberen linken Ecke zum Zeiger. Wechselt der Griff, wird er über [`GRIP_MS`] überblendet,
//! während das Bild dem Zeiger schon folgt: so springt weder die Größe noch die Lage.

use std::time::{Duration, Instant};

use crate::types::Rect;

/// So lange dauert der Wechsel auf einen neuen Griff (neue Größe am Zeiger).
pub(crate) const GRIP_MS: u32 = 160;

/// Schnell los, weich ankommen (kubisch). Außerhalb von 0..1 wird geklemmt.
pub(crate) fn ease_out(t: f64) -> f64 {
    let rest = 1.0 - t.clamp(0.0, 1.0);
    1.0 - rest * rest * rest
}

/// Zügig los, weich ankommen, aber sanfter als [`ease_out`] (quadratisch).
pub(crate) fn ease_out_soft(t: f64) -> f64 {
    let rest = 1.0 - t.clamp(0.0, 1.0);
    1.0 - rest * rest
}

/// Langsam los, schneller in der Mitte, weich ankommen (kubisch): für ein Bild, das in
/// eine Marke hineinschrumpft. Außerhalb von 0..1 wird geklemmt.
pub(crate) fn ease_in_out(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (2.0 - 2.0 * t).powi(3) / 2.0 }
}

/// Weicher Übergang von 0 (bis `a`) nach 1 (ab `b`).
fn smoothstep(a: f64, b: f64, t: f64) -> f64 {
    let x = ((t - a) / (b - a)).clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Wie die Deckkraft eines gleitenden Bildes mitgeht.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fade {
    /// Bleibt, wie sie ist.
    None,
    /// Blendet gleich zu Beginn ein (ein Bild wächst aus einer Marke).
    In,
    /// Blendet in der zweiten Hälfte aus (ein Bild schrumpft in eine Marke).
    Out,
}

impl Fade {
    /// Lage-Anteil zur Zeit `t`. Ein einblendendes Bild wäre mit dem schnellen Start von
    /// `ease_out` erst sichtbar, wenn es fast da ist, mit `ease_in_out` stünde es erst und
    /// spränge dann (beides in der VM gesehen).
    fn travel(self, t: f64) -> f64 {
        match self {
            Fade::In => ease_out_soft(t),
            Fade::Out => ease_in_out(t),
            Fade::None => ease_out(t),
        }
    }

    /// Deckkraft zur Zeit `t`; `None` lässt sie stehen.
    fn alpha(self, t: f64) -> Option<u8> {
        let k = match self {
            Fade::None => return None,
            Fade::In => smoothstep(0.0, 0.15, t),
            Fade::Out => 1.0 - smoothstep(0.45, 1.0, t),
        };
        Some((255.0 * k).round() as u8)
    }
}

/// Anteil 0..1 einer Bewegung von `ms` Dauer nach `elapsed`. Dauer 0 ist sofort am Ziel.
pub(crate) fn progress(elapsed: Duration, ms: u32) -> f64 {
    if ms == 0 {
        return 1.0;
    }
    (elapsed.as_secs_f64() * 1000.0 / f64::from(ms)).clamp(0.0, 1.0)
}

fn lerp(a: i32, b: i32, t: f64) -> i32 {
    (f64::from(a) + (f64::from(b) - f64::from(a)) * t).round() as i32
}

/// Zwischen zwei Rechtecken, Kante für Kante; bei 0 genau `a`, bei 1 genau `b`.
pub(crate) fn lerp_rect(a: Rect, b: Rect, t: f64) -> Rect {
    let t = t.clamp(0.0, 1.0);
    Rect::new(lerp(a.left, b.left, t), lerp(a.top, b.top, t), lerp(a.right, b.right, t), lerp(a.bottom, b.bottom, t))
}

/// Die Fläche des Bildes in einem Fenster der Größe `size`: ringsum `ring_px` Rand für den
/// Ring. Ein Ring, der breiter wäre als das halbe Fenster, wird so weit gekürzt, dass ein
/// Pixel Bild bleibt (ein leeres Ziel lehnt DWM ab).
pub(crate) fn inner(size: (i32, i32), ring_px: i32) -> Rect {
    let (w, h) = (size.0.max(1), size.1.max(1));
    let ring = ring_px.clamp(0, ((w.min(h) - 1) / 2).max(0));
    Rect::new(ring, ring, w - ring, h - ring)
}

/// `0xRRGGBB` als `COLORREF` (`0x00BBGGRR`).
pub(crate) fn colorref(rgb: u32) -> u32 {
    ((rgb & 0xFF) << 16) | (rgb & 0xFF00) | ((rgb >> 16) & 0xFF)
}

/// Wie ein Bild am Mauszeiger hängt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Grip {
    pub size: (i32, i32),
    /// Obere linke Ecke relativ zum Zeiger.
    pub offset: (i32, i32),
}

impl Grip {
    /// Der Griff, mit dem `rect` bei diesem Zeiger genau dort hinge, wo es liegt. Von ihm
    /// aus startet jeder Wechsel, damit das Bild beim Aufnehmen nicht springt.
    pub fn of(rect: Rect, pointer: (i32, i32)) -> Grip {
        Grip { size: (rect.width(), rect.height()), offset: (rect.left - pointer.0, rect.top - pointer.1) }
    }

    pub fn rect(self, pointer: (i32, i32)) -> Rect {
        Rect::from_xywh(pointer.0 + self.offset.0, pointer.1 + self.offset.1, self.size.0, self.size.1)
    }

    fn mix(self, to: Grip, t: f64) -> Grip {
        Grip {
            size: (lerp(self.size.0, to.size.0, t), lerp(self.size.1, to.size.1, t)),
            offset: (lerp(self.offset.0, to.offset.0, t), lerp(self.offset.1, to.offset.1, t)),
        }
    }
}

/// Was ein Bild gerade tut.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Motion {
    Still,
    Follow { from: Grip, to: Grip, since: Instant },
    Glide { from: Rect, to: Rect, since: Instant, ms: u32, hide: bool, fade: Fade },
}

/// Ein Schritt der Bewegung: wo das Bild jetzt liegt und was danach gilt.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Step {
    /// `None`: Lage bleibt (steht still, oder der Zeiger war nicht zu lesen).
    pub rect: Option<Rect>,
    pub next: Motion,
    /// Angekommen und soll verschwinden.
    pub hide: bool,
    /// Neue Deckkraft; `None`: bleibt.
    pub alpha: Option<u8>,
}

impl Motion {
    /// Braucht die Bewegung ein Bild je Bildschirmbild?
    pub fn is_moving(&self) -> bool {
        !matches!(self, Motion::Still)
    }

    /// Ab jetzt mit `to` am Zeiger hängen. `current` ist die Lage in diesem Augenblick:
    /// von ihr aus wird überblendet. Wer schon genau so hängt, läuft unverändert weiter,
    /// sonst finge die Überblendung bei jedem wiederholten Aufruf von vorn an.
    pub fn follow(self, to: Grip, current: Rect, pointer: (i32, i32), now: Instant) -> Motion {
        if let Motion::Follow { to: old, .. } = self
            && old == to
        {
            return self;
        }
        Motion::Follow { from: Grip::of(current, pointer), to, since: now }
    }

    /// Die Lage zum Zeitpunkt `now`. `pointer` ist `None`, wenn Windows den Zeiger gerade
    /// nicht verrät (gesperrter Bildschirm, UAC): dann bleibt ein folgendes Bild stehen.
    pub fn step(self, now: Instant, pointer: Option<(i32, i32)>) -> Step {
        match self {
            Motion::Still => Step { rect: None, next: self, hide: false, alpha: None },
            Motion::Follow { from, to, since } => {
                let t = ease_out(progress(now.saturating_duration_since(since), GRIP_MS));
                Step { rect: pointer.map(|p| from.mix(to, t).rect(p)), next: self, hide: false, alpha: None }
            }
            Motion::Glide { from, to, since, ms, hide, fade } => {
                let t = progress(now.saturating_duration_since(since), ms);
                let arrived = t >= 1.0;
                Step {
                    rect: Some(lerp_rect(from, to, fade.travel(t))),
                    next: if arrived { Motion::Still } else { self },
                    hide: arrived && hide,
                    alpha: fade.alpha(t),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn easing_starts_fast_and_arrives_exactly() {
        assert_eq!(ease_out(0.0), 0.0);
        assert_eq!(ease_out(1.0), 1.0);
        assert!(ease_out(0.5) > 0.8, "nach der halben Zeit ist der größte Teil des Wegs geschafft");
        assert!(ease_out(0.25) < ease_out(0.5));
    }

    #[test]
    fn easing_outside_the_duration_stays_at_the_ends() {
        assert_eq!(ease_out(-1.0), 0.0);
        assert_eq!(ease_out(7.0), 1.0);
    }

    #[test]
    fn a_motion_without_duration_is_already_there() {
        assert_eq!(progress(ms(0), 0), 1.0);
        assert_eq!(progress(ms(90), 180), 0.5);
        assert_eq!(progress(ms(500), 180), 1.0);
    }

    #[test]
    fn a_rect_between_two_rects_hits_both_ends_exactly() {
        let (a, b) = (Rect::new(0, 0, 100, 60), Rect::new(200, 100, 250, 130));
        assert_eq!(lerp_rect(a, b, 0.0), a);
        assert_eq!(lerp_rect(a, b, 1.0), b);
        assert_eq!(lerp_rect(a, b, 0.5), Rect::new(100, 50, 175, 95));
    }

    #[test]
    fn the_picture_leaves_the_ring_free_on_every_side() {
        assert_eq!(inner((400, 300), 3), Rect::new(3, 3, 397, 297));
        assert_eq!(inner((400, 300), 0), Rect::new(0, 0, 400, 300));
    }

    #[test]
    fn a_ring_wider_than_the_window_still_leaves_a_picture() {
        let r = inner((10, 6), 50);
        assert!(!r.is_empty());
        assert_eq!(r, Rect::new(2, 2, 8, 4));
        assert!(!inner((0, 0), 4).is_empty());
        assert_eq!(inner((40, 40), -5), Rect::new(0, 0, 40, 40));
    }

    #[test]
    fn ring_colours_swap_red_and_blue_for_gdi() {
        assert_eq!(colorref(0x3B82F6), 0x00F6823B);
        assert_eq!(colorref(0xFF000000 | 0x0000FF), 0x00FF0000);
    }

    #[test]
    fn a_following_picture_sits_at_pointer_plus_offset() {
        let grip = Grip { size: (300, 200), offset: (-150, 0) };
        assert_eq!(grip.rect((1000, 500)), Rect::new(850, 500, 1150, 700));
        assert_eq!(Grip::of(Rect::new(850, 500, 1150, 700), (1000, 500)), grip);
    }

    #[test]
    fn picking_a_picture_up_starts_where_it_lies() {
        let start = Instant::now();
        let lying = Rect::new(100, 100, 500, 400);
        let to = Grip { size: (200, 150), offset: (-100, 0) };
        let m = Motion::Still.follow(to, lying, (300, 120), start);
        assert_eq!(m.step(start, Some((300, 120))).rect, Some(lying));
    }

    #[test]
    fn a_new_size_at_the_pointer_blends_while_the_pointer_is_tracked() {
        let start = Instant::now();
        let to = Grip { size: (200, 100), offset: (-100, 0) };
        let m = Motion::Still.follow(to, Rect::new(0, 0, 400, 200), (200, 0), start);
        let mid = m.step(start + ms(40), Some((900, 700))).rect.unwrap();
        assert!(mid.width() < 400 && mid.width() > 200, "Größe unterwegs: {mid:?}");
        // Der Zeiger bleibt über der oberen Mitte, auch während die Größe wechselt.
        assert!((mid.center().0 - 900).abs() <= 1 && mid.top == 700, "{mid:?}");
        let done = m.step(start + ms(u64::from(GRIP_MS)), Some((900, 700)));
        assert_eq!(done.rect, Some(Rect::new(800, 700, 1000, 800)));
        assert!(done.next.is_moving(), "am Zeiger hängen endet nicht von selbst");
    }

    #[test]
    fn asking_for_the_same_grip_again_does_not_restart_the_blend() {
        let start = Instant::now();
        let to = Grip { size: (200, 100), offset: (0, 0) };
        let m = Motion::Still.follow(to, Rect::new(0, 0, 400, 200), (0, 0), start);
        assert_eq!(m.follow(to, Rect::new(5, 5, 300, 150), (9, 9), start + ms(50)), m);
        let other = Grip { size: (100, 50), offset: (0, 0) };
        assert_ne!(m.follow(other, Rect::new(5, 5, 300, 150), (9, 9), start + ms(50)), m);
    }

    #[test]
    fn a_following_picture_stays_put_while_the_pointer_is_unreadable() {
        let start = Instant::now();
        let to = Grip { size: (200, 100), offset: (0, 0) };
        let m = Motion::Still.follow(to, Rect::new(0, 0, 200, 100), (0, 0), start);
        let step = m.step(start + ms(10), None);
        assert_eq!((step.rect, step.next), (None, m));
    }

    #[test]
    fn a_glide_ends_at_its_target_and_then_stands_still() {
        let start = Instant::now();
        let (from, to) = (Rect::new(0, 0, 400, 200), Rect::new(1000, 500, 1100, 550));
        let m = Motion::Glide { from, to, since: start, ms: 180, hide: false, fade: Fade::None };
        let mid = m.step(start + ms(90), None);
        assert!(mid.next.is_moving() && mid.rect.unwrap().left > 500);
        let end = m.step(start + ms(180), None);
        assert_eq!(end, Step { rect: Some(to), next: Motion::Still, hide: false, alpha: None });
    }

    #[test]
    fn a_glide_that_hides_does_so_only_on_arrival() {
        let start = Instant::now();
        let m = Motion::Glide { from: Rect::new(0, 0, 10, 10), to: Rect::new(50, 50, 60, 60), since: start, ms: 100, hide: true, fade: Fade::None };
        assert!(!m.step(start + ms(99), None).hide);
        assert!(m.step(start + ms(100), None).hide);
    }

    #[test]
    fn a_glide_without_duration_jumps() {
        let start = Instant::now();
        let to = Rect::new(50, 50, 60, 60);
        let m = Motion::Glide { from: Rect::new(0, 0, 10, 10), to, since: start, ms: 0, hide: false, fade: Fade::None };
        assert_eq!(m.step(start, None), Step { rect: Some(to), next: Motion::Still, hide: false, alpha: None });
    }

    #[test]
    fn shrinking_into_a_mark_starts_slowly_and_fades_out_only_late() {
        let start = Instant::now();
        let (from, to) = (Rect::new(0, 0, 400, 200), Rect::new(1000, 500, 1100, 550));
        let m = Motion::Glide { from, to, since: start, ms: 200, hide: true, fade: Fade::Out };
        let early = m.step(start + ms(40), None);
        assert!(early.rect.unwrap().left < 100, "erst langsam los: {:?}", early.rect);
        assert_eq!(early.alpha, Some(255), "am Anfang noch ganz zu sehen");
        let late = m.step(start + ms(170), None).alpha.unwrap();
        assert!(late > 0 && late < 128, "kurz vor der Marke fast weg: {late}");
        let end = m.step(start + ms(200), None);
        assert_eq!((end.alpha, end.hide, end.rect), (Some(0), true, Some(to)));
    }

    #[test]
    fn growing_out_of_a_mark_is_fully_visible_long_before_it_lands() {
        let start = Instant::now();
        let m = Motion::Glide { from: Rect::new(0, 0, 40, 20), to: Rect::new(100, 100, 900, 500), since: start, ms: 200, hide: false, fade: Fade::In };
        assert_eq!(m.step(start, None).alpha, Some(0));
        let visible = m.step(start + ms(30), None);
        assert_eq!(visible.alpha, Some(255));
        assert!(visible.rect.unwrap().left < 30, "ganz zu sehen, solange es noch nah an der Marke ist: {:?}", visible.rect);
        let half = m.step(start + ms(100), None).rect.unwrap().left;
        assert!((40..80).contains(&half), "läuft gleichmäßig weiter statt zu springen: {half}");
        assert_eq!(m.step(start + ms(200), None).alpha, Some(255));
    }

    #[test]
    fn a_plain_glide_leaves_the_opacity_alone() {
        let start = Instant::now();
        let m = Motion::Glide { from: Rect::new(0, 0, 40, 20), to: Rect::new(100, 100, 900, 500), since: start, ms: 200, hide: false, fade: Fade::None };
        assert_eq!(m.step(start + ms(100), None).alpha, None);
    }

    #[test]
    fn the_in_out_curve_is_symmetric_and_hits_both_ends() {
        assert_eq!(ease_in_out(0.0), 0.0);
        assert_eq!(ease_in_out(1.0), 1.0);
        assert!((ease_in_out(0.5) - 0.5).abs() < 1e-9);
        assert!(ease_in_out(0.2) < 0.2 && ease_in_out(0.8) > 0.8);
    }
}
