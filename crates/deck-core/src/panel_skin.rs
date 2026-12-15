//! Form, Rand und Schatten des Panels als Bild und als Fensterausschnitt.
//!
//! Warum das nicht die Webview zeichnet: eine durchsichtige WebView2 glättet Schrift nur
//! in Graustufen, ClearType gibt es nur auf deckendem Grund. Das Panel-Fenster ist darum
//! deckend und auf sein Inneres zugeschnitten ([`interior`]); runde Ecken, Randlinie und
//! Schatten liegen als Bild in einem eigenen Fenster direkt darunter ([`render`]).
//!
//! Beim Ein- und Ausklappen wandert nur diese Form ([`shifted_spans`], [`shifted_image`]),
//! der Inhalt bleibt stehen: bewegte Schrift fiele für die Dauer auf Graustufen zurück.
//!
//! Maße wie in `app/src/logic/dock.ts` (Radius 18, Schatten `0 12px 24px -12px`), Farben
//! wie `--panel`, `--panel-border`, `--panel-shadow` in `app/src/styles/base.css`.

use crate::dock::{Area, Edge, panel_body};

const RADIUS: f64 = 18.0;
const BORDER: f64 = 1.0;
const SHADOW_SHIFT: f64 = 12.0;
const SHADOW_SIGMA: f64 = 12.0;
pub const OPEN_MS: f64 = 220.0;
pub const CLOSE_MS: f64 = 180.0;

/// Was das Aussehen bestimmt: Fenstergröße in Bildschirmpixeln, Kante, Bildschirmpixel
/// je CSS-Pixel (Monitor mal Zoom) und das Thema.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Skin {
    pub size: (i32, i32),
    pub edge: Edge,
    pub k: f64,
    pub light: bool,
}

/// Eine Zeile des Ausschnitts: `y`, von `x0` bis vor `x1`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub y: i32,
    pub x0: i32,
    pub x1: i32,
}

struct Colors {
    panel: [f64; 3],
    border: [f64; 3],
    shadow: [f64; 3],
    shadow_alpha: f64,
}

fn colors(light: bool) -> Colors {
    let rgb = |v: u32| [f64::from((v >> 16) & 255), f64::from((v >> 8) & 255), f64::from(v & 255)];
    if light {
        Colors { panel: rgb(0xfaf4ed), border: rgb(0xdfdad9), shadow: rgb(0x575279), shadow_alpha: 0.55 }
    } else {
        Colors { panel: rgb(0x1d1c1b), border: rgb(0x2b2927), shadow: rgb(0x000000), shadow_alpha: 0.7 }
    }
}

/// Farbe des Panels als `(r, g, b)`: der Grund der Webview, bevor die Seite malt.
pub fn panel_rgb(light: bool) -> (u8, u8, u8) {
    let c = colors(light).panel;
    (c[0] as u8, c[1] as u8, c[2] as u8)
}

fn px(css: f64, k: f64) -> i32 {
    (css * k).round() as i32
}

/// Ein Rechteck mit einzeln runden Ecken (links oben, rechts oben, rechts unten, links unten).
#[derive(Clone, Copy)]
struct Round {
    l: f64,
    t: f64,
    r: f64,
    b: f64,
    radius: f64,
    corners: [bool; 4],
}

impl Round {
    fn inside(&self, x: f64, y: f64) -> bool {
        if x < self.l || x >= self.r || y < self.t || y >= self.b {
            return false;
        }
        let q = self.radius;
        let (cx, cy, on) = match (x < self.l + q, x >= self.r - q, y < self.t + q, y >= self.b - q) {
            (true, _, true, _) => (self.l + q, self.t + q, self.corners[0]),
            (_, true, true, _) => (self.r - q, self.t + q, self.corners[1]),
            (_, true, _, true) => (self.r - q, self.b - q, self.corners[2]),
            (true, _, _, true) => (self.l + q, self.b - q, self.corners[3]),
            _ => return true,
        };
        !on || (x - cx).powi(2) + (y - cy).powi(2) <= q * q
    }

    /// Anteil des Pixels `(x, y)`, den die Form bedeckt (4 × 4 Proben, nur an den Ecken nötig).
    fn coverage(&self, x: i32, y: i32) -> f64 {
        let (fx, fy) = (f64::from(x), f64::from(y));
        let q = self.radius;
        let near_x = fx < self.l + q || fx + 1.0 > self.r - q;
        let near_y = fy < self.t + q || fy + 1.0 > self.b - q;
        if !(near_x && near_y) {
            return if self.inside(fx + 0.5, fy + 0.5) { 1.0 } else { 0.0 };
        }
        let mut hit = 0;
        for sy in 0..4 {
            for sx in 0..4 {
                if self.inside(fx + (f64::from(sx) + 0.5) / 4.0, fy + (f64::from(sy) + 0.5) / 4.0) {
                    hit += 1;
                }
            }
        }
        f64::from(hit) / 16.0
    }

    fn inset(&self, by: [f64; 4]) -> Round {
        let m = by.iter().copied().fold(0.0, f64::max);
        Round { l: self.l + by[0], t: self.t + by[1], r: self.r - by[2], b: self.b - by[3], radius: (self.radius - m).max(0.0), ..*self }
    }
}

/// Sichtbare Seiten: an der Bildschirmkante gibt es weder Rand noch runde Ecken.
fn free_sides(edge: Edge) -> [bool; 4] {
    // links, oben, rechts, unten
    match edge {
        Edge::Top => [true, false, true, true],
        Edge::Bottom => [true, true, true, false],
        Edge::Left => [false, true, true, true],
        Edge::Right => [true, true, false, true],
        Edge::Off => [true, true, true, true],
    }
}

fn outline(skin: &Skin) -> Round {
    let (w, h) = skin.size;
    let body = panel_body(skin.edge, Area::new(0, 0, w, h), skin.k);
    let s = free_sides(skin.edge);
    Round {
        l: f64::from(body.left),
        t: f64::from(body.top),
        r: f64::from(body.right),
        b: f64::from(body.bottom),
        radius: f64::from(px(RADIUS, skin.k)),
        corners: [s[0] && s[1], s[1] && s[2], s[2] && s[3], s[3] && s[0]],
    }
}

fn inner(skin: &Skin) -> Round {
    let b = f64::from(px(BORDER, skin.k).max(1));
    let s = free_sides(skin.edge);
    outline(skin).inset([0, 1, 2, 3].map(|i| if s[i] { b } else { 0.0 }))
}

/// Der Ausschnitt des Panel-Fensters: alle Pixel, die ganz im Inneren liegen (ohne
/// Randlinie und ohne die geglätteten Eckpixel; die zeigt das Bild darunter).
pub fn interior(skin: &Skin) -> Vec<Span> {
    let shape = inner(skin);
    let (w, h) = skin.size;
    let mut out = Vec::new();
    for y in (shape.t.floor() as i32).max(0)..(shape.b.ceil() as i32).min(h) {
        let full = |x: i32| shape.coverage(x, y) >= 1.0;
        let (lo, hi) = ((shape.l.floor() as i32).max(0), (shape.r.ceil() as i32).min(w));
        let Some(x0) = (lo..hi).find(|&x| full(x)) else { continue };
        let x1 = (x0..hi).rev().find(|&x| full(x)).map_or(x0, |x| x + 1);
        out.push(Span { y, x0, x1 });
    }
    out
}

/// Weg der Form bis ganz hinter die Kante (Bildschirmpixel): eigene Tiefe samt Schattenraum.
pub fn travel(skin: &Skin) -> (i32, i32) {
    let (w, h) = skin.size;
    match skin.edge {
        Edge::Top => (0, -h),
        Edge::Bottom => (0, h),
        Edge::Left => (-w, 0),
        Edge::Right => (w, 0),
        Edge::Off => (0, 0),
    }
}

/// Der Ausschnitt um `(dx, dy)` verschoben, auf das Fenster beschnitten.
pub fn shifted_spans(spans: &[Span], size: (i32, i32), (dx, dy): (i32, i32)) -> Vec<Span> {
    spans
        .iter()
        .map(|s| Span { y: s.y + dy, x0: (s.x0 + dx).max(0), x1: (s.x1 + dx).min(size.0) })
        .filter(|s| s.y >= 0 && s.y < size.1 && s.x0 < s.x1)
        .collect()
}

/// Das Bild um `(dx, dy)` verschoben; was hinausragt, fällt weg, was frei wird, ist leer.
pub fn shifted_image(bgra: &[u8], size: (i32, i32), (dx, dy): (i32, i32)) -> Vec<u8> {
    let (w, h) = (size.0.max(0) as usize, size.1.max(0) as usize);
    let mut out = vec![0u8; w * h * 4];
    if bgra.len() != out.len() || dx.unsigned_abs() as usize >= w && w > 0 || dy.unsigned_abs() as usize >= h && h > 0 {
        return out;
    }
    let cols = w - dx.unsigned_abs() as usize;
    let (sx, tx) = if dx >= 0 { (0, dx as usize) } else { (dx.unsigned_abs() as usize, 0) };
    for y in 0..h {
        let ty = y as i64 + i64::from(dy);
        if ty < 0 || ty >= h as i64 {
            continue;
        }
        let (from, to) = ((y * w + sx) * 4, (ty as usize * w + tx) * 4);
        out[to..to + cols * 4].copy_from_slice(&bgra[from..from + cols * 4]);
    }
    out
}

/// Dreimal Kastenfilter je Richtung: nah genug an der Glocke von `box-shadow`.
fn blur(a: &mut [f32], w: usize, h: usize, sigma: f64) {
    let width = ((12.0 * sigma * sigma / 3.0 + 1.0).sqrt().round() as usize).max(1) | 1;
    let r = width / 2;
    if r == 0 || w == 0 || h == 0 {
        return;
    }
    let mut line = vec![0f32; w.max(h)];
    let mut pass = |a: &mut [f32], len: usize, stride: usize, start: usize| {
        let mut sum = 0f32;
        for i in 0..=r.min(len - 1) {
            sum += a[start + i * stride];
        }
        for i in 0..len {
            line[i] = sum / width as f32;
            if i + r + 1 < len {
                sum += a[start + (i + r + 1) * stride];
            }
            if i >= r {
                sum -= a[start + (i - r) * stride];
            }
        }
        for i in 0..len {
            a[start + i * stride] = line[i];
        }
    };
    for _ in 0..3 {
        for y in 0..h {
            pass(a, w, 1, y * w);
        }
        for x in 0..w {
            pass(a, h, w, x);
        }
    }
}

/// Das Bild unter dem Panel: Schatten, darüber die Form in Panelfarbe mit Randlinie.
/// Vormultipliziertes BGRA, Zeilen von oben, genau `size` groß.
pub fn render(skin: &Skin) -> Vec<u8> {
    let (w, h) = (skin.size.0.max(0) as usize, skin.size.1.max(0) as usize);
    let c = colors(skin.light);
    let (out_shape, in_shape) = (outline(skin), inner(skin));
    let shift = f64::from(px(SHADOW_SHIFT, skin.k));
    let (sx, sy) = match skin.edge {
        Edge::Top | Edge::Off => (0.0, shift),
        Edge::Bottom => (0.0, -shift),
        Edge::Left => (shift, 0.0),
        Edge::Right => (-shift, 0.0),
    };
    let caster = out_shape.inset([shift; 4]);
    let caster = Round { l: caster.l + sx, r: caster.r + sx, t: caster.t + sy, b: caster.b + sy, ..caster };
    let mut shade = vec![0f32; w * h];
    for y in 0..h {
        for x in 0..w {
            shade[y * w + x] = caster.coverage(x as i32, y as i32) as f32;
        }
    }
    blur(&mut shade, w, h, SHADOW_SIGMA * skin.k);
    let mut out = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let cover = out_shape.coverage(x as i32, y as i32);
            let fill = in_shape.coverage(x as i32, y as i32).min(cover);
            let under = f64::from(shade[y * w + x]) * c.shadow_alpha * (1.0 - cover);
            let alpha = cover + under;
            let i = (y * w + x) * 4;
            for ch in 0..3 {
                let v = c.panel[ch] * fill + c.border[ch] * (cover - fill) + c.shadow[ch] * under;
                out[i + 2 - ch] = v.round().clamp(0.0, 255.0) as u8;
            }
            out[i + 3] = (alpha * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
    out
}

fn bezier(x1: f64, y1: f64, x2: f64, y2: f64, x: f64) -> f64 {
    let at = |a: f64, b: f64, t: f64| 3.0 * a * t * (1.0 - t).powi(2) + 3.0 * b * t * t * (1.0 - t) + t.powi(3);
    let (mut lo, mut hi) = (0.0, 1.0);
    for _ in 0..24 {
        let mid = (lo + hi) / 2.0;
        if at(x1, x2, mid) < x { lo = mid } else { hi = mid }
    }
    at(y1, y2, (lo + hi) / 2.0)
}

/// Fortschritt des Gleitens bei `t` in 0..1. Raus bremst weich ab, rein beschleunigt,
/// beides ohne Überschwingen (wie `slideTiming` in `dock.ts`).
pub fn ease(opening: bool, t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    if opening { bezier(0.22, 1.0, 0.36, 1.0, t) } else { bezier(0.4, 0.0, 0.9, 0.5, t) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn top(light: bool) -> Skin {
        Skin { size: (400, 224), edge: Edge::Top, k: 1.0, light }
    }

    fn pixel(img: &[u8], w: i32, x: i32, y: i32) -> [u8; 4] {
        let i = ((y * w + x) * 4) as usize;
        [img[i], img[i + 1], img[i + 2], img[i + 3]]
    }

    #[test]
    fn the_cutout_leaves_the_border_line_and_the_shadow_room_to_the_image_below() {
        let spans = interior(&top(true));
        let first = spans.first().unwrap();
        assert_eq!((first.y, first.x0, first.x1), (0, 1, 399), "an der Kante bündig, seitlich ohne Randlinie");
        assert_eq!(spans.last().unwrap().y, 198, "unten endet er eine Randlinie über dem Schattenraum");
        assert!(spans.iter().all(|s| s.y < 200));
    }

    #[test]
    fn free_corners_are_cut_round_and_docked_ones_stay_square() {
        let spans = interior(&top(true));
        let last = spans.last().unwrap();
        assert!(last.x0 > 10 && last.x1 < 390, "untere Ecken rund: {last:?}");
        let floating = interior(&Skin { edge: Edge::Off, ..top(true) });
        assert!(floating.first().unwrap().x0 > 10, "frei schwebend sind auch die oberen rund");
    }

    #[test]
    fn the_image_is_opaque_panel_inside_and_a_fading_shadow_below() {
        let skin = top(true);
        let img = render(&skin);
        assert_eq!(pixel(&img, 400, 200, 100), [0xed, 0xf4, 0xfa, 255]);
        assert_eq!(pixel(&img, 400, 0, 100), [0xd9, 0xda, 0xdf, 255], "Randlinie an der freien Seite");
        assert_eq!(pixel(&img, 400, 200, 0), [0xed, 0xf4, 0xfa, 255], "keine an der Bildschirmkante");
        let (near, far) = (pixel(&img, 400, 200, 202)[3], pixel(&img, 400, 200, 222)[3]);
        assert!(near > far && near > 20 && far < 12, "Schatten läuft im Schattenraum aus: {near} → {far}");
        assert_eq!(pixel(&img, 400, 1, 222)[3] < 40, true, "Ecke unten links ist fast leer");
    }

    #[test]
    fn every_cutout_pixel_is_fully_covered_by_the_shape() {
        for k in [1.0, 1.25, 1.5, 0.87] {
            let skin = Skin { size: (px(400.0, k), px(224.0, k)), edge: Edge::Top, k, light: false };
            let img = render(&skin);
            for s in interior(&skin) {
                for x in [s.x0, s.x1 - 1] {
                    assert_eq!(pixel(&img, skin.size.0, x, s.y)[3], 255, "k={k} y={} x={x}", s.y);
                }
            }
        }
    }

    #[test]
    fn shifting_moves_shape_and_cutout_together_and_drops_what_leaves_the_window() {
        let skin = top(true);
        let (spans, img) = (interior(&skin), render(&skin));
        let (dx, dy) = (0, -100);
        let moved = shifted_spans(&spans, skin.size, (dx, dy));
        assert_eq!(moved.first().unwrap().y, 0);
        assert_eq!(moved.len(), spans.len() - 100);
        let shifted = shifted_image(&img, skin.size, (dx, dy));
        assert_eq!(pixel(&shifted, 400, 200, 50), pixel(&img, 400, 200, 150));
        assert_eq!(pixel(&shifted, 400, 200, 200), [0, 0, 0, 0], "frei gewordene Zeilen sind leer");
        let gone = travel(&skin);
        assert!(shifted_spans(&spans, skin.size, gone).is_empty());
        assert!(shifted_image(&img, skin.size, gone).iter().all(|&b| b == 0));
    }

    #[test]
    fn the_slide_starts_and_ends_exactly_and_never_overshoots() {
        for opening in [true, false] {
            assert!(ease(opening, 0.0).abs() < 1e-3);
            assert!((ease(opening, 1.0) - 1.0).abs() < 1e-3);
            let mut last = 0.0;
            for i in 0..=50 {
                let v = ease(opening, f64::from(i) / 50.0);
                assert!(v >= last - 1e-6 && v <= 1.0 + 1e-6);
                last = v;
            }
        }
        assert!(ease(true, 0.3) > 0.6, "raus: schnell da, weich gelandet");
        assert!(ease(false, 0.5) < 0.3, "rein: langsam los");
    }
}
