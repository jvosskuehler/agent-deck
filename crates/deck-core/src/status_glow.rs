//! Der Schein: der Zustand eines Agenten als weiches Leuchten, das von den Kanten seines
//! Fensters nach innen ausläuft. Hier wird
//! das Bild gerechnet; gezeigt wird es in einem durchklickbaren Fenster direkt über dem
//! Agentenfenster (`app/src-tauri/src/terminal/status_glow.rs`).
//!
//! Zwei Lagen wie zwei innere Schatten: eine enge, die die Kante fasst, und eine weite, die
//! ausläuft. Beide sind die weichgezeichnete Fläche außerhalb des Fensters.

use crate::arrange::Area;
use crate::group_shadow::RingPaint;
use crate::view::Status;

/// Weite der äußeren Lage bei 100 %.
const REACH: f64 = 28.0;
/// Weite der engen Lage bei 100 %.
const TIGHT: f64 = 5.0;
const TIGHT_ALPHA: f64 = 0.5;
const WIDE_ALPHA: f64 = 0.42;
/// So viel schwächer leuchtet ein ruhender Agent: er soll da sein, aber nicht rufen.
const QUIET: f64 = 0.6;

/// So lange blendet ein Schein über, wenn er erscheint, verschwindet oder die Farbe
/// wechselt. Ein harter Wechsel sah nach dem Klick in ein fertiges Fenster wie ein Ruckeln aus.
pub const FADE_MS: f64 = 200.0;

/// Deckung des ganzen Scheinfensters `elapsed_ms` nach Beginn einer Blende von `from` nach
/// `to` (0 bis 255). Schnell am Anfang, weich am Ende: schon das erste Bild nach dem Klick
/// soll zeigen, dass etwas geschieht.
pub fn fade_alpha(elapsed_ms: f64, from: u8, to: u8) -> u8 {
    let t = (elapsed_ms / FADE_MS).clamp(0.0, 1.0);
    let t = if t.is_nan() { 1.0 } else { t };
    let eased = 1.0 - (1.0 - t).powi(3);
    (f64::from(from) + (f64::from(to) - f64::from(from)) * eased).round() as u8
}

/// Wechselt der Schein, kommt der neue über den alten und blendet ein, solange er
/// mindestens so kräftig ist; der alte geht erst, wenn er verdeckt ist. Ein schwächerer
/// liegt dagegen sofort voll unter dem alten, der darüber ausblendet. Zwei halb
/// durchsichtige Bilder übereinander ließen den Rand mitten in der Blende einknicken.
pub fn fades_in_over(old_strength: f64, new_strength: f64) -> bool {
    new_strength >= old_strength
}

/// Wie kräftig der Schein eines Agenten im Zustand `status` ist (1 = voll).
pub fn strength(status: Status) -> f64 {
    if status == Status::Idle { QUIET } else { 1.0 }
}

/// Die Fläche des Scheins um das Fenster `window`, dessen Ring `ring` breit und nach `paint`
/// gemalt ist. In der Naht beginnt er an der Linie, also schon im Ring, der dort nur Papier
/// ist: sonst bliebe zwischen Linie und Schein ein heller Streifen. Trägt das Fenster die
/// Linie rundum (es liegt frei), beginnt er am Fenster.
pub fn glow_area(window: Area, ring: i64, paint: RingPaint) -> Area {
    match paint {
        RingPaint::Solid(_) => window,
        RingPaint::Seam { line_px, right, bottom, .. } => {
            let line = |own: bool| if own { line_px.clamp(0, ring) } else { 0 };
            (window.0 - ring, window.1 - ring, window.2 + ring - line(right), window.3 + ring - line(bottom))
        }
    }
}

/// So weit läuft der Schein nach innen, in Pixeln bei Skalierung `factor` (1.5 = 150 %).
pub fn glow_px(factor: f64) -> i64 {
    (REACH * if factor.is_nan() { 1.0 } else { factor }).round() as i64
}

/// Fehlerfunktion nach Abramowitz und Stegun 7.1.26, auf 1,5e-7 genau.
fn erf(x: f64) -> f64 {
    let t = 1.0 / (1.0 + 0.327_591_1 * x.abs());
    let poly = t * (0.254_829_592 + t * (-0.284_496_736 + t * (1.421_413_741 + t * (-1.453_152_027 + t * 1.061_405_429))));
    (1.0 - poly * (-x * x).exp()).copysign(x)
}

/// Wie viel der Strecke `0..len` an der Stelle `at` nach dem Weichzeichnen (Gauß, `sigma`)
/// noch übrig ist: 1 tief innen, 0,5 genau auf einer Kante.
fn inside(at: f64, len: f64, sigma: f64) -> f64 {
    let phi = |z: f64| 0.5 * (1.0 + erf(z / std::f64::consts::SQRT_2));
    phi(at / sigma) - phi((at - len) / sigma)
}

/// Das Bild des Scheins: `w` × `h` Pixel in der Farbe `rgb`, an den Kanten am kräftigsten,
/// nach `blur` Pixeln ausgelaufen, die Mitte durchsichtig. BGRA vormultipliziert, Zeilen
/// von oben; `factor` ist die Skalierung des Fensters, `strength` dämpft ([`strength`]).
pub fn render_glow(w: i64, h: i64, blur: i64, factor: f64, rgb: u32, strength: f64) -> Vec<u8> {
    let (w, h) = (w.max(0) as usize, h.max(0) as usize);
    let factor = if factor.is_nan() { 1.0 } else { factor };
    let wide = (blur.max(1) as f64) / 2.0;
    let tight = (TIGHT * factor / 2.0).min(wide);
    // Dahinter liegt die Deckung unter einem Tausendstel: nichts mehr zu malen.
    let band = (blur.max(1) as usize) * 3 / 2;
    let axis = |len: usize, sigma: f64| -> Vec<f64> { (0..len).map(|i| inside(i as f64 + 0.5, len as f64, sigma)).collect() };
    let (xt, xw, yt, yw) = (axis(w, tight), axis(w, wide), axis(h, tight), axis(h, wide));
    let (r, g, b) = (f64::from(rgb >> 16 & 0xFF), f64::from(rgb >> 8 & 0xFF), f64::from(rgb & 0xFF));
    let mut px = vec![0u8; w * h * 4];
    for (row, pixels) in px.chunks_exact_mut(w.max(1) * 4).enumerate() {
        let edge_row = row < band || row + band >= h;
        for (col, p) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            if !(edge_row || col < band || col + band >= w) {
                continue;
            }
            let near = TIGHT_ALPHA * (1.0 - xt[col] * yt[row]);
            let far = WIDE_ALPHA * (1.0 - xw[col] * yw[row]);
            let a = (1.0 - (1.0 - near) * (1.0 - far)) * strength.clamp(0.0, 1.0);
            let part = |c: f64| (c * a).round() as u8;
            *p = [part(b), part(g), part(r), (a * 255.0).round() as u8];
        }
    }
    px
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alpha(px: &[u8], w: usize, x: usize, y: usize) -> u8 {
        px[(y * w + x) * 4 + 3]
    }

    #[test]
    fn the_glow_is_strongest_at_the_edge_and_gone_in_the_middle() {
        let px = render_glow(200, 120, 28, 1.0, 0x4F86C6, 1.0);
        let row: Vec<u8> = (0..100).map(|x| alpha(&px, 200, x, 60)).collect();
        assert!(row.windows(2).all(|p| p[0] >= p[1]), "nach innen nie kräftiger: {row:?}");
        assert!((70..110).contains(&row[0]), "an der Kante zu sehen, ohne zu knallen: {}", row[0]);
        assert!(row[27] < 8, "nach der Weite fast weg: {}", row[27]);
        assert_eq!(alpha(&px, 200, 100, 60), 0, "die Mitte bleibt frei");
        assert_eq!(alpha(&px, 200, 0, 60), alpha(&px, 200, 199, 60), "links wie rechts");
        assert_eq!(alpha(&px, 200, 100, 0), alpha(&px, 200, 100, 119), "oben wie unten");
    }

    #[test]
    fn the_colors_are_premultiplied_so_a_faint_pixel_does_not_shine() {
        let px = render_glow(200, 120, 28, 1.0, 0x4F86C6, 1.0);
        for p in px.as_chunks::<4>().0 {
            assert!(p[0] <= p[3] && p[1] <= p[3] && p[2] <= p[3], "{p:?}");
        }
        let edge = &px[(60 * 200) * 4..(60 * 200) * 4 + 4];
        assert!(edge[0] > edge[1] && edge[1] > edge[2], "Blau bleibt Blau (BGRA): {edge:?}");
    }

    #[test]
    fn a_larger_scale_lets_the_glow_reach_further() {
        assert_eq!([1.0, 1.5, f64::NAN].map(glow_px), [28, 42, 28], "ohne Auskunft wie 100 %");
        let (near, far) = (render_glow(300, 200, 14, 1.0, 0xE8813F, 1.0), render_glow(300, 200, 56, 1.0, 0xE8813F, 1.0));
        assert!(alpha(&far, 300, 20, 100) > alpha(&near, 300, 20, 100));
    }

    #[test]
    fn a_resting_agent_glows_weaker_than_one_that_is_busy() {
        assert!(strength(Status::Idle) < strength(Status::Thinking));
        assert_eq!(strength(Status::Waiting), 1.0);
        let (busy, quiet) = (render_glow(200, 120, 28, 1.0, 0x9893A5, 1.0), render_glow(200, 120, 28, 1.0, 0x9893A5, strength(Status::Idle)));
        assert!(alpha(&quiet, 200, 0, 60) < alpha(&busy, 200, 0, 60));
        assert!(alpha(&quiet, 200, 0, 60) > 30, "aber zu sehen");
    }

    #[test]
    fn in_the_seam_the_glow_starts_at_the_line_and_around_a_lone_window_at_the_window() {
        let window = (102, 102, 898, 598);
        let seam = |right, bottom| RingPaint::Seam { paper: 0, line: 0, line_px: 1, right, bottom };
        assert_eq!(glow_area(window, 2, seam(false, false)), (100, 100, 900, 600), "über den ganzen Ring");
        assert_eq!(glow_area(window, 2, seam(true, true)), (100, 100, 899, 599), "die eigene Linie bleibt frei");
        assert_eq!(glow_area(window, 2, RingPaint::Solid(0)), window, "die Linie rundum bleibt frei");
    }

    #[test]
    fn a_fade_answers_at_once_ends_exactly_on_target_and_stays_there() {
        assert_eq!(fade_alpha(0.0, 0, 255), 0);
        assert_eq!(fade_alpha(FADE_MS, 0, 255), 255);
        assert_eq!(fade_alpha(FADE_MS * 5.0, 255, 0), 0, "danach bleibt es");
        assert!(fade_alpha(1000.0 / 60.0, 255, 0) < 200, "nach einem Bild schon deutlich: {}", fade_alpha(1000.0 / 60.0, 255, 0));
        assert!(fade_alpha(FADE_MS * 0.9, 255, 0) <= 2, "weich am Ende");
        let steps: Vec<u8> = (0..=20).map(|i| fade_alpha(FADE_MS * f64::from(i) / 20.0, 255, 0)).collect();
        assert!(steps.windows(2).all(|p| p[0] >= p[1]), "nie zurück: {steps:?}");
        assert_eq!(fade_alpha(-5.0, 40, 200), 40, "eine Uhr, die zurückspringt, beginnt von vorn");
    }

    #[test]
    fn a_weaker_glow_lies_under_the_old_one_a_stronger_or_equal_one_over_it() {
        let (done, idle) = (strength(Status::Done), strength(Status::Idle));
        assert!(!fades_in_over(done, idle), "Klick in einen fertigen Agenten: Grau liegt unter dem Grün");
        assert!(fades_in_over(idle, done));
        assert!(fades_in_over(done, strength(Status::Waiting)), "gleich kräftig: Farbwechsel von oben");
    }

    #[test]
    fn a_window_smaller_than_the_glow_still_gets_an_image_of_its_size() {
        assert_eq!(render_glow(10, 6, 28, 1.0, 0xFFFFFF, 1.0).len(), 10 * 6 * 4);
        assert!(render_glow(0, 0, 28, 1.0, 0xFFFFFF, 1.0).is_empty());
    }
}
