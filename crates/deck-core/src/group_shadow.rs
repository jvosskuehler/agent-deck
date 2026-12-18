//! Ein Schatten für eine ganze Gruppe bündig liegender Agentenfenster.
//!
//! Windows gibt jedem Fenster seinen eigenen Schatten. Liegen die Agenten als Raster
//! Kante an Kante, fällt er nicht auf den Hintergrund, sondern auf den Nachbarn: jedes
//! Fenster hat dann an einer Seite einen dunklen Streifen. Darum bekommen bündig liegende
//! Fenster ihren eigenen Schatten abgestellt und zusammen EINEN, der um die ganze Gruppe
//! läuft; zwischen ihnen bleibt nur eine dünne Naht. Wer frei liegt oder über einem
//! anderen, behält den Schatten von Windows.
//!
//! In der Naht liegt eine feine Linie, der Rest des Rings ist Papier wie das Terminal. Den
//! Zustand zeigt der Schein an den Kanten (`crate::status_glow`). Die Randfarbe von Windows
//! taugt dafür nicht: mit dem Schatten stellt das Deck den Rahmen von Windows ab, und sie
//! bleibt unsichtbar (gemessen 11.11.2026).
//!
//! Hier steht die Rechnung: welche Fenster eine Gruppe sind ([`groups`]) und wie ihr
//! Schatten als Bild aussieht ([`render`]). Das Fenster dafür macht `deck-win`.

use crate::arrange::Area;
use crate::view::Status;

/// Breite des Rings um ein Agentenfenster in Pixeln, bei Skalierung `factor` (1.5 = 150 %).
/// Um so viel bleibt jede Kachel an jeder Seite kleiner; die Naht zwischen zwei Kacheln ist
/// also doppelt so breit.
pub fn ring_px(factor: f64) -> i64 {
    2 * line_px(factor)
}

/// Breite der Linie in der Naht: ein Pixel bei 100 %, zwei bei 150 %, nie null.
pub fn line_px(factor: f64) -> i64 {
    if factor.is_nan() { 1 } else { ((1.34 * factor).round() as i64).max(1) }
}

/// Farbe der Linie zwischen den Kacheln und um ein frei liegendes Fenster (`0xRRGGBB`).
pub fn line_rgb(light: bool) -> u32 {
    if light { 0xCECACD } else { 0x4A4744 }
}

/// Farbe des Zustands (`0xRRGGBB`): die Pigmente aus `docs/DESIGN.md`, für den Schein und
/// die Vorschaubilder der Standby-Ablage. Auch ein ruhender Agent bekommt eine: ein Fenster
/// ganz ohne sähe zwischen farbigen Nachbarn aus wie vergessen.
pub fn ring_rgb(status: Status, light: bool) -> u32 {
    match (status, light) {
        (Status::Waiting, true) => 0xE8813F,
        (Status::Thinking, true) => 0x4F86C6,
        (Status::Done, true) => 0x4FA36A,
        (Status::Lost, true) => 0xC4536F,
        (Status::Waiting, false) => 0xF5A27C,
        (Status::Thinking, false) => 0x8DB9EE,
        (Status::Done, false) => 0x86D2A3,
        (Status::Lost, false) => 0xF08A9E,
        (Status::Idle | Status::None, true) => 0x9893A5,
        (Status::Idle | Status::None, false) => 0x8E8A84,
    }
}

/// Wie der Schatten aussieht, in Pixeln.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// So weit reicht der Schatten.
    pub radius: i64,
    /// So weit fällt er nach unten.
    pub drop: i64,
    /// Deckung direkt an der Kante (0 bis 1).
    pub strength: f64,
    /// Breite des Rings um jedes Fenster ([`ring_px`]).
    pub seam: i64,
    /// Farbe des Rings um ein Fenster, dessen Zustand das Deck nicht kennt, `0xRRGGBB`.
    pub seam_rgb: u32,
    /// So weit reicht die Farbe von jeder Kante nach innen unter das Fenster; weiter innen
    /// bleibt das Bild durchsichtig. Genug für die paar Pixel, um die Windows ein Fenster
    /// ohne Schatten kleiner zeichnet, aber keine Fläche: wo ein Fenster gerade nicht
    /// liegt (es klappt auf, zieht um, zeichnet sich neu), sieht man sonst statt seiner
    /// eine Wand in der Farbe seines Zustands (17.11.2026: „auf einmal alles grün“).
    pub inset: i64,
    /// Farbe unter dem Rand jedes Fensters: der Hintergrund des Terminals. In der Farbe des
    /// Rings wäre er dort breiter, wo Windows das Fenster kleiner zeichnet (die oberste
    /// Zeile fehlt immer: die waagerechte Naht war 3 px breit, die senkrechte 2).
    pub under_rgb: u32,
}

impl Look {
    /// Das Aussehen bei Skalierung `factor`, Naht in der Farbe `seam_rgb`, unter den
    /// Fenstern `under_rgb`.
    pub fn at(factor: f64, seam_rgb: u32, under_rgb: u32) -> Look {
        let f = if factor.is_nan() || factor <= 0.0 { 1.0 } else { factor };
        Look {
            radius: (30.0 * f).round() as i64,
            drop: (9.0 * f).round() as i64,
            strength: 0.42,
            seam: ring_px(f),
            seam_rgb,
            inset: (8.0 * f).round() as i64,
            under_rgb,
        }
    }
}

/// Die Nachbarn von `rects[at]` rechts und unten: Stellen in `rects`, deren Kante der
/// rechten bzw. unteren Kante gegenüberliegt, höchstens `tol` entfernt.
pub fn neighbours(rects: &[Area], at: usize, tol: i64) -> (Option<usize>, Option<usize>) {
    let a = rects[at];
    let overlap = |a0: i64, a1: i64, b0: i64, b1: i64| a1.min(b1) - a0.max(b0) > tol;
    let near = |gap: i64| (-tol..=tol).contains(&gap);
    let find = |hit: &dyn Fn(Area) -> bool| rects.iter().enumerate().find(|(i, b)| *i != at && hit(**b)).map(|(i, _)| i);
    let right = find(&|b| near(b.0 - a.2) && overlap(a.1, a.3, b.1, b.3));
    let below = find(&|b| near(b.1 - a.3) && overlap(a.0, a.2, b.0, b.2));
    (right, below)
}

/// Wie der Ring eines Fensters gemalt wird.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RingPaint {
    /// Rundum deckend in einer Farbe.
    Solid(u32),
    /// Als Naht: der Ring in `paper` (Hintergrund des Terminals, also unsichtbar), an der
    /// rechten bzw. unteren Kante außen eine Linie `line_px` breit in `line`. Jede Naht
    /// gehört so genau einem Fenster, dem linken oder oberen; an der Bildschirmkante
    /// steht keine.
    Seam { paper: u32, line: u32, line_px: i64, right: bool, bottom: bool },
}

/// Liegen `a` und `b` Kante an Kante? Der Spalt darf höchstens `tol` breit sein (die
/// Naht plus Rundung), und sie müssen sich entlang der Kante wirklich gegenüberliegen.
/// Fenster, die sich überdecken, liegen nicht bündig.
fn flush(a: Area, b: Area, tol: i64) -> bool {
    let side = |a0: i64, a1: i64, b0: i64, b1: i64| a1.min(b1) - a0.max(b0);
    let across = side(a.0, a.2, b.0, b.2);
    let down = side(a.1, a.3, b.1, b.3);
    let near = |gap: i64| (-tol..=tol).contains(&gap);
    (near(-across) && down > tol) || (near(-down) && across > tol)
}

/// Die Gruppen bündig liegender Fenster: jede ist eine Liste von Stellen in `rects`,
/// aufsteigend. Ein Fenster ohne bündigen Nachbarn gehört zu keiner.
pub fn groups(rects: &[Area], tol: i64) -> Vec<Vec<usize>> {
    let mut group: Vec<Option<usize>> = vec![None; rects.len()];
    let mut out: Vec<Vec<usize>> = Vec::new();
    for start in 0..rects.len() {
        if group[start].is_some() {
            continue;
        }
        let id = out.len();
        let mut members = vec![start];
        group[start] = Some(id);
        let mut next = 0;
        while next < members.len() {
            let at = members[next];
            next += 1;
            for other in 0..rects.len() {
                if group[other].is_none() && flush(rects[at], rects[other], tol) {
                    group[other] = Some(id);
                    members.push(other);
                }
            }
        }
        if members.len() > 1 {
            members.sort_unstable();
            out.push(members);
        } else {
            group[start] = Some(usize::MAX);
        }
    }
    out
}

/// Liegen die Fenster `new` genau wie `old`, nur alle um denselben Versatz verschoben
/// (gleiche Größen, gleiche Abstände)? Dann der Versatz: das fertige Bild darf mitziehen,
/// statt neu gemalt zu werden. Das Umziehen auf einen Monitor gleicher Auflösung kostet so
/// nur ein Verschieben, kein Malen und Hochladen ganzer Bildschirmflächen.
pub fn shifted(old: &[Area], new: &[Area]) -> Option<(i64, i64)> {
    let (a, b) = (old.first()?, new.first()?);
    if old.len() != new.len() {
        return None;
    }
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    old.iter().zip(new).all(|(o, n)| (o.0 + dx, o.1 + dy, o.2 + dx, o.3 + dy) == *n).then_some((dx, dy))
}

/// Liegt `new` noch größtenteils dort, wo `old` lag (mindestens die Hälfte der kleineren
/// Fläche gemeinsam)? Dann wird ein Rand im selben Bild übermalt, statt erst weggenommen:
/// ändert sich nur die Naht um ein paar Pixel, blinzelte er sonst ein Bild lang.
pub fn mostly_overlaps(old: Area, new: Area) -> bool {
    let size = |a: Area| (a.2 - a.0).max(0) * (a.3 - a.1).max(0);
    let common = (old.0.max(new.0), old.1.max(new.1), old.2.min(new.2), old.3.min(new.3));
    let smaller = size(old).min(size(new));
    smaller > 0 && 2 * size(common) >= smaller
}

/// Die Fläche, die das Schattenbild der Gruppe braucht: ihre Hülle plus Schatten.
pub fn bounds(rects: &[Area], look: &Look) -> Option<Area> {
    let first = rects.first()?;
    let hull = rects.iter().fold(*first, |h, r| (h.0.min(r.0), h.1.min(r.1), h.2.max(r.2), h.3.max(r.3)));
    let m = look.radius + look.seam;
    Some((hull.0 - m, hull.1 - m, hull.2 + m, hull.3 + m + look.drop))
}

/// Abstand des Punkts von einem Rechteck (0 = darin).
fn distance(x: i64, y: i64, r: Area) -> f64 {
    let dx = (r.0 - x).max(x - (r.2 - 1)).max(0) as f64;
    let dy = (r.1 - y).max(y - (r.3 - 1)).max(0) as f64;
    (dx * dx + dy * dy).sqrt()
}

/// Das Schattenbild der Gruppe über der Fläche `area` ([`bounds`]): BGRA, Zeile für
/// Zeile von oben, Farbe mit der Deckung vormultipliziert (so will es Windows).
///
/// Unter dem Rand jedes Fensters ([`Look::inset`] nach innen) und einen Ring breit darum
/// liegt deckend seine Farbe aus `colors` (fehlt sie, die Nahtfarbe): in der Naht stoßen
/// so die Farben der beiden Nachbarn aneinander. Die Mitte unter dem Fenster bleibt
/// durchsichtig. Außen herum fällt der Schatten weich ab, nach unten versetzt.
pub fn render(rects: &[Area], colors: &[u32], area: Area, look: &Look) -> Vec<u8> {
    let (w, h) = ((area.2 - area.0).max(0) as usize, (area.3 - area.1).max(0) as usize);
    let mut px = vec![0u8; w * h * 4];
    let bgra = |rgb: u32| [(rgb & 0xFF) as u8, (rgb >> 8 & 0xFF) as u8, (rgb >> 16 & 0xFF) as u8, 255];
    let half = look.seam;
    for (row, line) in px.chunks_exact_mut(w.max(1) * 4).enumerate() {
        let y = area.1 + row as i64;
        for (i, r) in rects.iter().enumerate() {
            let seam = bgra(colors.get(i).copied().unwrap_or(look.seam_rgb));
            if y < r.1 - half || y >= r.3 + half {
                continue;
            }
            let from = (r.0 - half - area.0).clamp(0, w as i64) as usize;
            let to = (r.2 + half - area.0).clamp(0, w as i64) as usize;
            for p in line[from * 4..to * 4].as_chunks_mut::<4>().0 {
                p.copy_from_slice(&seam);
            }
        }
        // Nur was die Fenster nicht verdecken, braucht Schatten; das ist der kleinste Teil.
        let near: Vec<Area> = rects
            .iter()
            .filter(|r| y - look.drop >= r.1 - look.radius && y - look.drop < r.3 + look.radius)
            .copied()
            .collect();
        if near.is_empty() || look.radius <= 0 {
            continue;
        }
        for (col, p) in line.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            if p[3] != 0 {
                continue;
            }
            let x = area.0 + col as i64;
            let d = near.iter().map(|r| distance(x, y - look.drop, *r)).fold(f64::MAX, f64::min);
            let t = 1.0 - d / look.radius as f64;
            if t > 0.0 {
                p[3] = (look.strength * t * t * 255.0).round() as u8;
            }
        }
    }
    let clip = |v: i64, max: usize| v.clamp(0, max as i64) as usize;
    let under = bgra(look.under_rgb);
    for r in rects {
        let (x0, x1) = (clip(r.0 - area.0, w), clip(r.2 - area.0, w));
        for row in clip(r.1 - area.1, h)..clip(r.3 - area.1, h) {
            for p in px[(row * w + x0) * 4..(row * w + x1) * 4].as_chunks_mut::<4>().0 {
                p.copy_from_slice(&under);
            }
        }
    }
    // Die Mitte unter jedem Fenster wieder frei.
    for r in rects {
        let (x0, x1) = (clip(r.0 + look.inset - area.0, w), clip(r.2 - look.inset - area.0, w));
        let (y0, y1) = (clip(r.1 + look.inset - area.1, h), clip(r.3 - look.inset - area.1, h));
        if x0 >= x1 {
            continue;
        }
        for row in y0..y1 {
            px[(row * w + x0) * 4..(row * w + x1) * 4].fill(0);
        }
    }
    px
}

/// Das Bild eines einzelnen Statusrings: `w` × `h` Pixel, außen ein `ring` breiter Rand
/// deckend nach `paint`, innen durchsichtig (dort liegt das Fenster). BGRA, Zeilen von oben.
/// Jedes Agentenfenster bekommt so ein Bild direkt hinter sich: der Ring bleibt bei
/// seinem Fenster, auch wenn es allein nach vorn geholt wird und zwischen ihm und den
/// anderen Agenten ein fremdes Fenster liegt.
pub fn render_ring(w: i64, h: i64, ring: i64, paint: RingPaint) -> Vec<u8> {
    let (w, h, ring) = (w.max(0) as usize, h.max(0) as usize, ring.max(0) as usize);
    let bgra = |rgb: u32| [(rgb & 0xFF) as u8, (rgb >> 8 & 0xFF) as u8, (rgb >> 16 & 0xFF) as u8, 255];
    let (band, line, line_px, right, bottom) = match paint {
        RingPaint::Solid(rgb) => (bgra(rgb), bgra(rgb), 0, false, false),
        RingPaint::Seam { paper, line, line_px, right, bottom } => (bgra(paper), bgra(line), (line_px.max(0) as usize).min(ring), right, bottom),
    };
    let mut px = vec![0u8; w * h * 4];
    for (row, pixels) in px.chunks_exact_mut(w.max(1) * 4).enumerate() {
        let edge_row = row < ring || row + ring >= h;
        let line_row = bottom && row + line_px >= h;
        for (col, p) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            if edge_row || col < ring || col + ring >= w {
                let on_line = line_row || (right && col + line_px >= w);
                p.copy_from_slice(if on_line { &line } else { &band });
            }
        }
    }
    px
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_seam_that_shifts_by_a_few_pixels_is_painted_over_a_window_that_moves_away_is_not() {
        let tile = (0, 760, 960, 1140);
        assert!(mostly_overlaps(tile, (0, 760, 958, 1140)), "die Naht der gefüllten Kachel");
        assert!(mostly_overlaps(tile, (0, 760, 1920, 1140)), "doppelt so breit: die kleinere liegt ganz darin");
        assert!(!mostly_overlaps(tile, (1920, 760, 2880, 1140)), "auf einen anderen Platz");
        assert!(!mostly_overlaps(tile, (0, 760, 0, 1140)), "ohne Fläche");
    }

    #[test]
    fn a_seam_is_a_fine_line_at_the_right_and_lower_edge_of_a_ring_in_paper() {
        let paint = RingPaint::Seam { paper: 0xFAF4ED, line: 0x112233, line_px: 1, right: true, bottom: false };
        let px = render_ring(10, 8, 2, paint);
        let at = |x: usize, y: usize| [px[(y * 10 + x) * 4], px[(y * 10 + x) * 4 + 1], px[(y * 10 + x) * 4 + 2], px[(y * 10 + x) * 4 + 3]];
        let (paper, line) = ([0xED, 0xF4, 0xFA, 255], [0x33, 0x22, 0x11, 255]);
        for y in [0, 4, 7] {
            assert_eq!(at(9, y), line, "rechts außen die Linie, von Kante zu Kante ({y})");
            assert_eq!(at(8, y), paper, "daneben Papier ({y})");
        }
        for (x, y) in [(0, 4), (4, 0), (4, 7), (1, 1)] {
            assert_eq!(at(x, y), paper, "links, oben, unten keine Linie ({x},{y})");
        }
        assert_eq!(at(4, 4), [0, 0, 0, 0], "die Mitte bleibt frei");
        let both = render_ring(10, 8, 2, RingPaint::Seam { paper: 0xFAF4ED, line: 0x112233, line_px: 1, right: true, bottom: true });
        assert_eq!(both[(7 * 10 + 4) * 4..(7 * 10 + 4) * 4 + 4], line, "unten ebenso");
        assert_eq!(both[(6 * 10 + 4) * 4..(6 * 10 + 4) * 4 + 4], paper);
    }

    #[test]
    fn the_neighbours_to_the_right_and_below_are_found_across_the_seam() {
        // Raster 2 × 2 mit 2 px Naht; das vierte Feld fehlt.
        let rects = [(0, 0, 99, 99), (101, 0, 200, 99), (0, 101, 99, 200)];
        assert_eq!(neighbours(&rects, 0, 3), (Some(1), Some(2)));
        assert_eq!(neighbours(&rects, 1, 3), (None, None), "rechts oben: unter ihm ist frei");
        assert_eq!(neighbours(&rects, 2, 3), (None, None));
        let corner = [(0, 0, 99, 99), (101, 101, 200, 200)];
        assert_eq!(neighbours(&corner, 0, 3), (None, None), "über Eck zählt nicht");
    }

    #[test]
    fn a_single_ring_is_a_solid_band_around_an_empty_middle() {
        let px = render_ring(10, 8, 2, RingPaint::Solid(0x112233));
        let at = |x: usize, y: usize| [px[(y * 10 + x) * 4], px[(y * 10 + x) * 4 + 1], px[(y * 10 + x) * 4 + 2], px[(y * 10 + x) * 4 + 3]];
        assert_eq!(px.len(), 10 * 8 * 4);
        for (x, y) in [(0, 0), (1, 4), (8, 4), (5, 1), (5, 6), (9, 7)] {
            assert_eq!(at(x, y), [0x33, 0x22, 0x11, 255], "Rand bei {x},{y}");
        }
        for (x, y) in [(2, 2), (7, 5), (5, 4)] {
            assert_eq!(at(x, y), [0, 0, 0, 0], "Mitte bei {x},{y}");
        }
    }

    fn look() -> Look {
        Look { radius: 10, drop: 2, strength: 0.5, seam: 1, seam_rgb: 0x112233, inset: 5, under_rgb: 0xFAF4ED }
    }

    fn at(px: &[u8], area: Area, x: i64, y: i64) -> [u8; 4] {
        let w = (area.2 - area.0) as usize;
        let i = ((y - area.1) as usize * w + (x - area.0) as usize) * 4;
        [px[i], px[i + 1], px[i + 2], px[i + 3]]
    }

    #[test]
    fn windows_lying_edge_to_edge_form_one_group_and_a_lone_one_none() {
        // Raster 2 × 2 mit einer Naht von 1 px, dazu eines frei daneben.
        let rects = [(0, 0, 99, 99), (100, 0, 199, 99), (0, 100, 99, 199), (400, 0, 500, 100)];
        assert_eq!(groups(&rects, 3), [vec![0, 1, 2]]);
        assert!(groups(&rects[3..], 3).is_empty());
    }

    #[test]
    fn overlapping_windows_and_windows_meeting_only_at_a_corner_are_not_flush() {
        let stacked = [(0, 0, 100, 100), (40, 40, 140, 140)];
        assert!(groups(&stacked, 3).is_empty(), "übereinander: jedes behält seinen Schatten");
        let corner = [(0, 0, 100, 100), (100, 100, 200, 200)];
        assert!(groups(&corner, 3).is_empty());
    }

    #[test]
    fn two_blocks_far_apart_are_two_groups() {
        let rects = [(0, 0, 100, 100), (100, 0, 200, 100), (1000, 0, 1100, 100), (1100, 0, 1200, 100)];
        assert_eq!(groups(&rects, 3), [vec![0, 1], vec![2, 3]]);
    }

    #[test]
    fn the_ring_follows_the_scaling_and_never_vanishes() {
        assert_eq!([1.0, 1.5, 2.0, 0.2, f64::NAN].map(line_px), [1, 2, 3, 1, 1]);
        assert_eq!([1.0, 1.5, 2.0].map(ring_px), [2, 4, 6], "Papier neben der Linie");
        assert_eq!(Look::at(1.5, 0, 0).radius, 45);
    }

    #[test]
    fn a_block_moved_as_a_whole_is_shifted_one_that_changed_shape_is_not() {
        let old = [(0, 0, 800, 600), (802, 0, 1600, 600)];
        assert_eq!(shifted(&old, &[(2560, 3, 3360, 603), (3362, 3, 4160, 603)]), Some((2560, 3)));
        assert_eq!(shifted(&old, &old), Some((0, 0)));
        assert_eq!(shifted(&old, &[(2560, 3, 3360, 603), (3362, 3, 4170, 603)]), None, "ein Fenster breiter");
        assert_eq!(shifted(&old, &[(2560, 3, 3360, 603)]), None, "eines weniger");
        assert_eq!(shifted(&[], &[]), None);
    }

    #[test]
    fn each_half_of_the_seam_takes_the_status_color_of_its_window() {
        // Zwei Kacheln mit 2 px Naht, Ring 1 px: jede Hälfte trägt die Farbe ihres Fensters.
        let rects = [(0, 0, 99, 100), (101, 0, 200, 100)];
        let area = bounds(&rects, &look()).unwrap();
        let waiting = ring_rgb(Status::Waiting, true);
        let px = render(&rects, &[waiting], area, &look());
        assert_eq!(at(&px, area, 99, 50), [0x3F, 0x81, 0xE8, 255], "linke Hälfte: Rückfrage");
        assert_eq!(at(&px, area, 100, 50), [0x33, 0x22, 0x11, 255], "rechte Hälfte: ohne Farbe die Naht");
        assert_eq!(ring_rgb(Status::Idle, true), 0x9893A5, "auch ein ruhender Agent hat seinen Ring");
        assert_ne!(ring_rgb(Status::Done, true), ring_rgb(Status::Done, false), "dunkel eigene Pigmente");
    }

    #[test]
    fn the_gap_between_the_windows_is_filled_with_the_seam_color() {
        let rects = [(0, 0, 99, 100), (100, 0, 200, 100)];
        let area = bounds(&rects, &look()).unwrap();
        assert_eq!(area, (-11, -11, 211, 113));
        let px = render(&rects, &[], area, &look());
        assert_eq!(px.len(), 222 * 124 * 4);
        assert_eq!(at(&px, area, 99, 50), [0x33, 0x22, 0x11, 255], "im Spalt: Nahtfarbe als BGRA");
        assert_eq!(at(&px, area, -1, 50), [0x33, 0x22, 0x11, 255], "Saum um die Gruppe");
    }

    #[test]
    fn under_the_middle_of_a_window_the_image_stays_clear() {
        let rects = [(0, 0, 99, 100), (101, 0, 200, 100)];
        let area = bounds(&rects, &look()).unwrap();
        let px = render(&rects, &[ring_rgb(Status::Done, true)], area, &look());
        assert_eq!(at(&px, area, 50, 50), [0, 0, 0, 0], "keine grüne Wand, wenn das Fenster gerade fehlt");
        assert_eq!(at(&px, area, 150, 50), [0, 0, 0, 0]);
        assert_eq!(at(&px, area, 94, 50), [0xED, 0xF4, 0xFA, 255], "unter dem Rand des Fensters Papier, nicht die Farbe des Rings");
        assert_eq!(at(&px, area, 0, 0), [0xED, 0xF4, 0xFA, 255], "auch unter der obersten Zeile, die Windows nicht zeichnet");
        assert_eq!(at(&px, area, 99, 50)[3], 255, "in der Naht bleibt die Farbe");
        assert_eq!(at(&px, area, 93, 50), [0, 0, 0, 0], "ab `inset` nach innen frei");
    }

    #[test]
    fn the_shadow_fades_outwards_and_falls_downwards() {
        let rects = [(0, 0, 100, 100)];
        let area = bounds(&rects, &look()).unwrap();
        let px = render(&rects, &[], area, &look());
        let below = at(&px, area, 50, 104)[3];
        let far_below = at(&px, area, 50, 109)[3];
        let above = at(&px, area, 50, -5)[3];
        assert!(below > far_below && far_below > 0, "{below} {far_below}");
        assert!(below > above, "unten kräftiger als oben: {below} {above}");
        assert_eq!(at(&px, area, -11, -11), [0, 0, 0, 0], "ganz außen nichts");
        assert_eq!(at(&px, area, 50, 104)[..3], [0, 0, 0], "Schatten ist schwarz");
    }
}
