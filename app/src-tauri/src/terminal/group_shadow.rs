//! Wo um die Agentenfenster Schatten, Naht und Schein liegen (`deck_core::group_shadow`,
//! `deck_core::status_glow`). Gezeigt wird es in `crate::border_layers`.
//!
//! [`ShadowWatch`] schaut, welche Agentenfenster Kante an Kante liegen. Denen stellt es
//! den Schatten von Windows ab (er fiele sonst auf den Nachbarn) und plant je Gruppe
//! einen gemeinsamen. Frei liegende und gestapelte Fenster behalten ihren eigenen. Zwischen
//! den Kacheln läuft eine feine Linie, um ein frei liegendes Fenster rundum; den Zustand
//! zeigt der Schein ([`crate::status_glow`]).
//!
//! Jedes Agentenfenster bekommt seinen Ring als eigenes Fenster direkt hinter sich: der
//! Schatten der Gruppe liegt hinter ihrem untersten Fenster, und wer ein einzelnes nach vorn
//! klickt, während ein fremdes Fenster dazwischen liegt, sähe an ihm sonst gar keinen Rand.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock, RwLock};
use std::time::{Duration, Instant};

use deck_core::arrange::Area;
use deck_core::group_shadow::{Look, RingPaint, bounds, groups, line_px, line_rgb, neighbours, ring_px, ring_rgb, shifted};
use deck_core::status_glow::{glow_area, glow_px, strength};
use deck_core::view::Status;
use deck_core::wt::{WINDOW_CLASS, paper_for};
use deck_win::effects::Desktop;
use deck_win::{Hwnd, Rect};

use crate::status_glow::Glow;
use crate::wt_host::{HostMap, WtHost};

/// Zustand je Slot, wie die Kachel ihn zeigt. Der Takt schreibt, der Rahmen-Thread liest.
pub type StatusMap = Arc<RwLock<HashMap<String, Status>>>;

/// Die eine Zustandstafel der App.
pub fn statuses() -> StatusMap {
    static MAP: OnceLock<StatusMap> = OnceLock::new();
    MAP.get_or_init(StatusMap::default).clone()
}

/// Der Schatten einer Gruppe: wo ihre Fenster liegen und hinter welchem er liegt.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub rects: Vec<Area>,
    /// Das unterste Fenster der Gruppe; der Schatten kommt direkt dahinter.
    pub below: Hwnd,
    pub look: Look,
}

impl Plan {
    /// Ist `next` derselbe Schatten, nur als Ganzes verschoben? Dann zieht das Bild mit.
    pub fn moves_to(&self, next: &Plan) -> bool {
        self.look == next.look && shifted(&self.rects, &next.rects).is_some()
    }

    /// Muss der alte Schatten weg, bevor der neue gemalt ist? Nur wenn er woanders stünde:
    /// bleibt die Fläche der Gruppe dieselbe (Fenster tauschen nur die Plätze), malt das
    /// neue Bild über das alte, ohne Lücke. Vorher blinzelte der Schatten bei jedem
    /// Umsortieren einmal (gemessen 24.11.2026, tools/probe, `reorder`).
    pub fn stale_in(&self, next: &Plan) -> bool {
        next.rects != self.rects && !self.moves_to(next) && bounds(&next.rects, &next.look) != bounds(&self.rects, &self.look)
    }
}

/// Der Ring eines Agentenfensters: wo es liegt, wie breit und wie gemalt.
#[derive(Clone, Debug, PartialEq)]
pub struct Ring {
    pub hwnd: Hwnd,
    pub rect: Area,
    pub width: i64,
    pub paint: RingPaint,
}

impl Ring {
    /// Die Fläche des Ringfensters: das Agentenfenster plus Ringbreite rundum.
    pub fn area(&self) -> Rect {
        let (r, m) = (self.rect, self.width);
        Rect::new((r.0 - m) as i32, (r.1 - m) as i32, (r.2 + m) as i32, (r.3 + m) as i32)
    }

    /// Ist `next` derselbe Ring, nur verschoben? Dann zieht das Bild mit.
    pub fn moves_to(&self, next: &Ring) -> bool {
        self.paint == next.paint && self.carried_to(next).is_some()
    }

    /// Der alte Ring am Platz von `next`, wenn er dort passt (gleiche Größe). Beim Tauschen
    /// zweier Kacheln ändert sich nur die Naht: bis sie neu gemalt ist, zieht der alte mit,
    /// statt zu fehlen (gemessen 24.12.2026, tools/probe, `reorder`: 31 ms ohne Ring).
    pub fn carried_to(&self, next: &Ring) -> Option<Ring> {
        let same_size = self.width == next.width && shifted(&[self.rect], &[next.rect]).is_some();
        same_size.then(|| Ring { rect: next.rect, ..self.clone() })
    }
}

pub struct ShadowWatch {
    desktop: Arc<dyn Desktop>,
    hosts: HostMap,
    statuses: StatusMap,
    /// Die freie Kachel, wenn jemand sie füllt (`crate::wt_gap::filled`).
    pub filled: crate::wt_gap::FilledCell,
    /// Je Agentenfenster: hat es seinen Schatten von Windows (`true`) oder nicht?
    own_shadow: HashMap<Hwnd, bool>,
    pub plans: Vec<Plan>,
    /// Ein Ring je offenem Agentenfenster, ob es in einer Gruppe liegt oder frei.
    pub rings: Vec<Ring>,
    /// Ein Schein je Agent mit bekanntem Zustand.
    pub glows: Vec<Glow>,
    /// Die Agentenfenster des letzten Blicks mit ihrem Slot.
    slots: Vec<(Hwnd, String)>,
    /// Fertige Agenten, die eben nach vorn kamen ([`ShadowWatch::saw`]), seit wann.
    seen: HashMap<String, Instant>,
}

/// So lange gilt ein fertiger Agent nach dem Klick als gesehen, auch wenn der Takt des Decks
/// noch „fertig“ meldet. Der Takt holt es in dieser Zeit nach (`Deck::mark_seen_read`).
const SEEN_HOLD: Duration = Duration::from_secs(3);

impl ShadowWatch {
    pub fn new(desktop: Arc<dyn Desktop>, hosts: HostMap, statuses: StatusMap) -> ShadowWatch {
        ShadowWatch {
            desktop,
            hosts,
            statuses,
            filled: Default::default(),
            own_shadow: HashMap::new(),
            plans: Vec::new(),
            rings: Vec::new(),
            glows: Vec::new(),
            slots: Vec::new(),
            seen: HashMap::new(),
        }
    }

    /// `fg` kam eben nach vorn. War es ein fertiger Agent, zeigt der Schein ihn ab sofort
    /// als gesehen, wie es das Deck mit seinem nächsten Takt tut: sonst bliebe er bis zu
    /// einem halben Takt grün und blendete erst dann aus. `true`, wenn sich dadurch etwas ändert.
    pub fn saw(&mut self, fg: Option<Hwnd>) -> bool {
        let Some(slot) = fg.and_then(|h| self.slots.iter().find(|(w, _)| *w == h)).map(|(_, s)| s.clone()) else {
            return false;
        };
        let done = self.statuses.read().is_ok_and(|m| m.get(&slot) == Some(&Status::Done));
        if done {
            self.seen.insert(slot, Instant::now());
        }
        done
    }

    /// Der Agent im Fenster `fg`, wenn sein Schein gerade „fertig“ zeigt.
    pub fn unread(&self, fg: Option<Hwnd>) -> Option<&str> {
        let (_, slot) = self.slots.iter().find(|(w, _)| Some(*w) == fg)?;
        let status = *self.statuses.read().ok()?.get(slot)?;
        (self.shown(slot, status) == Status::Done).then_some(slot.as_str())
    }

    /// Der Zustand, den der Schein zeigt: ein eben gesehener fertiger Agent ruht schon.
    fn shown(&self, slot: &str, status: Status) -> Status {
        if status == Status::Done && self.seen.get(slot).is_some_and(|at| at.elapsed() < SEEN_HOLD) { Status::Idle } else { status }
    }

    /// Einmal hinschauen. `true`, wenn sich Schatten, Ringe oder Schein geändert haben.
    pub fn step(&mut self) -> bool {
        let mut found: Vec<(Hwnd, Area, String)> = self
            .desktop
            .class_windows(WINDOW_CLASS)
            .into_iter()
            .filter(|w| !w.minimized)
            .filter_map(|w| Some((w.hwnd, WtHost::slot_of_title(&self.hosts, &w.title)?)))
            .filter_map(|(h, slot)| self.desktop.frame_rect(h).map(|r| (h, area(r), slot)))
            .collect();
        // Feste Reihenfolge: Windows zählt die Fenster von vorn nach hinten auf. Sonst hieß
        // jeder Fokuswechsel „andere Gruppe“, der Schatten wurde weggenommen und neu gemalt
        // und fehlte dabei einen Augenblick (gemessen 24.11.2026, tools/probe, `focus`).
        found.sort_by(|a, b| a.2.cmp(&b.2));
        let wins: Vec<(Hwnd, Area)> = found.iter().map(|(h, r, _)| (*h, *r)).collect();
        let rects: Vec<Area> = wins.iter().map(|(_, r)| *r).collect();
        let scale = |h: Hwnd| self.desktop.scale_of(h);
        // Der Spalt zwischen zwei Kacheln sind zwei Ringe. Dazu reichlich Luft: ohne Schatten
        // zeichnet Windows ein Fenster ein paar Pixel kleiner (bei 150 % bis zu 4 je
        // Seite). Wäre die Grenze enger, fiele ein Fenster durch das Abstellen aus der
        // Gruppe, bekäme den Schatten zurück, läge wieder bündig, und so fort.
        let tol = wins.iter().map(|(h, _)| 2 * ring_px(scale(*h)) + (6.0 * scale(*h)).round() as i64).max().unwrap_or(8);
        let parts = groups(&rects, tol);

        // Windows-Schatten: aus für Fenster in einer Gruppe, an für alle anderen. Auch
        // „an“ wird einmal gesetzt: ein früheres Deck kann ihn abgestellt haben.
        let grouped: Vec<usize> = parts.iter().flatten().copied().collect();
        self.own_shadow.retain(|h, _| wins.iter().any(|(w, _)| w == h));
        for (i, (hwnd, _)) in wins.iter().enumerate() {
            let own = !grouped.contains(&i);
            if self.own_shadow.get(hwnd) != Some(&own) && self.desktop.set_shadow(*hwnd, own).is_ok() {
                self.own_shadow.insert(*hwnd, own);
            }
        }

        let z = self.desktop.z_order();
        let depth = |h: Hwnd| z.iter().position(|x| *x == h).unwrap_or(usize::MAX);
        let light = self.desktop.light_theme() != Some(false);
        let status = self.statuses.read().map(|m| m.clone()).unwrap_or_default();
        // Hat das Deck es übernommen (oder ist die Frist um), braucht es den Vorgriff nicht mehr.
        self.seen.retain(|slot, at| at.elapsed() < SEEN_HOLD && status.get(slot) == Some(&Status::Done));
        let (paper, line) = (paper_for(Some(light)), line_rgb(light));
        let plans: Vec<Plan> = parts
            .iter()
            .filter_map(|members| {
                let below = members.iter().map(|i| wins[*i].0).max_by_key(|h| depth(*h))?;
                // Die Linien malen die Ringe, der Schatten der Gruppe trägt keine Farbe.
                let look = Look::at(scale(below), paper, paper);
                Some(Plan { rects: members.iter().map(|i| rects[*i]).collect(), below, look })
            })
            .collect();
        let mut across = rects.clone();
        across.extend(self.filled.lock().ok().and_then(|f| *f).map(area));
        let paint = |i: usize| {
            if !grouped.contains(&i) {
                return RingPaint::Solid(line);
            }
            let (right, below) = neighbours(&across, i, tol);
            RingPaint::Seam { paper, line, line_px: line_px(scale(wins[i].0)), right: right.is_some(), bottom: below.is_some() }
        };
        let rings: Vec<Ring> =
            wins.iter().enumerate().map(|(i, (hwnd, rect))| Ring { hwnd: *hwnd, rect: *rect, width: ring_px(scale(*hwnd)), paint: paint(i) }).collect();
        let glow = |((hwnd, _, slot), ring): (&(Hwnd, Area, String), &Ring)| {
            let state = status.get(slot).copied().filter(|s| *s != Status::None).map(|s| self.shown(slot, s))?;
            let rect = glow_area(ring.rect, ring.width, ring.paint);
            Some(Glow { hwnd: *hwnd, rect, rgb: ring_rgb(state, light), strength: strength(state), blur: glow_px(scale(*hwnd)), scale: scale(*hwnd) })
        };
        let glows: Vec<Glow> = found.iter().zip(&rings).filter_map(glow).collect();
        self.slots = found.iter().map(|(h, _, s)| (*h, s.clone())).collect();
        let changed = plans != self.plans || rings != self.rings || glows != self.glows;
        self.plans = plans;
        self.rings = rings;
        self.glows = glows;
        changed
    }
}

fn area(r: Rect) -> Area {
    (i64::from(r.left), i64::from(r.top), i64::from(r.right), i64::from(r.bottom))
}

#[cfg(test)]
#[path = "group_shadow_tests.rs"]
mod tests;
