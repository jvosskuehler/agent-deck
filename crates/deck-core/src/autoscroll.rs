//! Scrollen mit der mittleren Maustaste wie im Browser: wo die Taste gedrückt wird, liegt
//! der Anker; je weiter die Maus darüber oder darunter steht, desto schneller läuft das
//! Gespräch in diese Richtung. Halten und loslassen beendet es; ein kurzer Klick lässt es
//! laufen, bis wieder eine Maustaste gedrückt wird.
//!
//! Hier steht die Rechnung, in Rastschritten des Mausrads. Den Haken und das Senden macht
//! `deck-win` (`mouse_hook`), die Verdrahtung die App.

/// Schlüssel in `deck_settings.json`; `false` schaltet es ab.
pub const SETTING: &str = "middle_scroll";

/// So nah am Anker ruht das Scrollen, in Punkten.
pub const DEAD_PT: f64 = 14.0;
/// Bis hierhin gilt Drücken und Loslassen als Klick (das Scrollen bleibt an).
pub const CLICK_SECS: f64 = 0.3;
/// Kantenlänge des Ankerzeichens in Punkten.
pub const ANCHOR_PT: f64 = 28.0;

const MAX_RATE: f64 = 45.0;
/// Längster Schritt, den ein Takt zählt: nach einem Hänger springt das Gespräch nicht.
const MAX_STEP: f64 = 0.1;

/// Rastschritte je Sekunde für die Maus `dy` Pixel unter (+) oder über (−) dem Anker.
/// Positiv scrollt nach oben, wie das Mausrad zählt.
pub fn rate(dy: f64, scale: f64) -> f64 {
    let s = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
    let d = dy.abs() / s - DEAD_PT;
    if d <= 0.0 {
        return 0.0;
    }
    let speed = (2.0 + 0.1 * d + 0.0012 * d * d).min(MAX_RATE);
    if dy > 0.0 { -speed } else { speed }
}

/// Ein laufendes Scrollen. Zeiten sind Sekunden einer beliebigen, stetigen Uhr.
#[derive(Debug, Clone, PartialEq)]
pub struct Session {
    pub anchor: (i32, i32),
    scale: f64,
    pressed: f64,
    last: f64,
    sticky: bool,
    carry: f64,
}

impl Session {
    pub fn start(anchor: (i32, i32), scale: f64, now: f64) -> Session {
        Session { anchor, scale, pressed: now, last: now, sticky: false, carry: 0.0 }
    }

    fn resting(&self, cursor: (i32, i32)) -> bool {
        rate(f64::from(cursor.1 - self.anchor.1), self.scale) == 0.0
    }

    /// Die mittlere Taste geht hoch. `true` = das Scrollen ist zu Ende.
    pub fn release(&mut self, cursor: (i32, i32), now: f64) -> bool {
        if self.sticky {
            return false;
        }
        self.sticky = now - self.pressed < CLICK_SECS && self.resting(cursor);
        !self.sticky
    }

    /// Läuft es nach einem Klick weiter, ohne dass die Taste gehalten wird?
    pub fn sticky(&self) -> bool {
        self.sticky
    }

    /// Ein Takt: so viele ganze Rastschritte sind seit dem letzten fällig.
    pub fn tick(&mut self, cursor: (i32, i32), now: f64) -> i32 {
        let dt = (now - self.last).clamp(0.0, MAX_STEP);
        self.last = now;
        let r = rate(f64::from(cursor.1 - self.anchor.1), self.scale);
        if r == 0.0 {
            self.carry = 0.0;
            return 0;
        }
        self.carry += r * dt;
        let whole = self.carry.trunc();
        self.carry -= whole;
        whole as i32
    }
}

/// Das Ankerzeichen: `size` × `size` Pixel BGRA, vormultipliziert, Zeilen von oben. Eine
/// runde Scheibe mit Punkt in der Mitte und je einem Pfeil nach oben und unten.
pub fn anchor_image(size: i64, light: bool) -> Vec<u8> {
    let n = size.max(1) as usize;
    let (disc, ink): ([f64; 3], [f64; 3]) =
        if light { ([250.0, 244.0, 237.0], [87.0, 82.0, 121.0]) } else { ([36.0, 34.0, 32.0], [230.0, 224.0, 214.0]) };
    let c = (n as f64 - 1.0) / 2.0;
    let r = n as f64 / 2.0;
    let mut px = vec![0u8; n * n * 4];
    for (i, p) in px.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = ((i % n) as f64 - c, (i / n) as f64 - c);
        let d = (x * x + y * y).sqrt();
        let cover = (r - d).clamp(0.0, 1.0);
        if cover == 0.0 {
            continue;
        }
        // Pfeile: Dreiecke mit der Spitze bei ±0,62 r, Grundseite bei ±0,34 r.
        let ay = y.abs() / r;
        let arrow = (0.34..=0.62).contains(&ay) && x.abs() / r <= (0.62 - ay) * 0.9;
        let marked = d <= r * 0.13 || arrow || d >= r - 1.2;
        let rgb = if marked { ink } else { disc };
        let a = cover * if marked { 1.0 } else { 0.92 };
        *p = [(rgb[2] * a) as u8, (rgb[1] * a) as u8, (rgb[0] * a) as u8, (a * 255.0) as u8];
    }
    px
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn near_the_anchor_nothing_scrolls_and_further_away_it_gets_faster() {
        assert_eq!(rate(0.0, 1.0), 0.0);
        assert_eq!(rate(-14.0, 1.0), 0.0);
        assert_eq!(rate(20.0, 1.5), 0.0, "die ruhige Zone wächst mit der Skalierung");
        let (near, far) = (rate(-40.0, 1.0), rate(-300.0, 1.0));
        assert!(near > 0.0 && far > near, "über dem Anker nach oben, weiter weg schneller");
        assert!(rate(40.0, 1.0) < 0.0, "unter dem Anker nach unten");
        assert_eq!(rate(-5000.0, 1.0), 45.0, "nie schneller als die Grenze");
    }

    #[test]
    fn holding_scrolls_until_the_button_is_released() {
        let mut s = Session::start((500, 500), 1.0, 10.0);
        let mut sent = 0;
        for i in 1..=60 {
            sent += s.tick((500, 700), 10.0 + f64::from(i) / 60.0);
        }
        let per_sec = rate(200.0, 1.0);
        assert!((f64::from(sent) - per_sec).abs() <= 1.0, "eine Sekunde = {per_sec} Schritte, gesendet {sent}");
        assert!(s.release((500, 700), 11.0), "nach dem Halten ist Schluss");
    }

    #[test]
    fn a_quick_click_keeps_scrolling_until_the_next_button() {
        let mut s = Session::start((500, 500), 1.0, 10.0);
        assert!(!s.release((502, 503), 10.1), "Klick: es bleibt an");
        assert!(s.sticky());
        assert!(s.tick((500, 300), 10.2) >= 0);
        assert!(!s.release((500, 300), 12.0), "das Loslassen des zweiten Klicks beendet nichts");
    }

    #[test]
    fn a_quick_flick_away_from_the_anchor_is_holding_not_a_click() {
        let mut s = Session::start((500, 500), 1.0, 10.0);
        assert!(s.release((500, 600), 10.1));
    }

    #[test]
    fn a_stalled_tick_does_not_make_the_chat_jump() {
        let mut s = Session::start((500, 500), 1.0, 10.0);
        assert!(s.tick((500, 5000), 15.0) <= 5, "fünf Sekunden Hänger zählen wie ein Zehntel");
    }

    #[test]
    fn the_anchor_is_a_round_disc_with_clear_corners() {
        let px = anchor_image(28, false);
        assert_eq!(px.len(), 28 * 28 * 4);
        assert_eq!(&px[..4], [0, 0, 0, 0], "Ecke durchsichtig");
        let mid = (14 * 28 + 14) * 4;
        assert_eq!(px[mid + 3], 255, "Punkt in der Mitte deckend");
        for p in px.as_chunks::<4>().0 {
            assert!(p[0] <= p[3] && p[1] <= p[3] && p[2] <= p[3], "vormultipliziert");
        }
    }
}
