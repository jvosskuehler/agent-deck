//! Ein Agentenfenster ziehen: aus dem Raster an den Rand (weglegen) oder an einen anderen
//! Platz im Raster (`standby_reorder.rs`), oder von seiner Marke zurück ins Raster.
//!
//! Wie `dock_drag.rs` meldet die Oberfläche nur, DASS gezogen wird; Rust folgt dem Zeiger,
//! bis die Taste los ist. Am Zeiger hängt nicht das Fenster selbst, sondern ein verkleinertes
//! Live-Abbild (`deck_win::thumbs`): es zeichnet die DWM, ruckelt nicht und verdeckt wenig.
//! Das echte Fenster liegt so lange außerhalb aller Monitore. Die übrigen Fenster bleiben
//! beim Ziehen liegen (ein Terminal, das seine Größe ändert, zeichnet neu); umgelegt wird
//! erst beim Loslassen, wie jedes Umlegen unter dem Vorhang des Hosts.

use std::sync::Arc;
use std::time::{Duration, Instant};

use deck_core::dock::Area;
use deck_core::group_shadow::{ring_px, ring_rgb};
use deck_core::grid_move::cell_of;
use deck_core::standby::{self, Hover, Origin, Side, Target};
use deck_core::standby_view::DragScene;
use deck_core::wt::WINDOW_CLASS;
use deck_win::effects::Desktop;
use deck_win::thumbs::{ThumbId, Thumbs};
use deck_win::Hwnd;
use tauri::AppHandle;

use crate::applog::note;
use crate::native;
use crate::standby::{area, rect, sync_host};
use crate::standby_grip::Covers;
use crate::standby_peek::{hand_over, offscreen, reveal_offscreen};
use crate::standby_reorder::move_to;
use crate::standby_return::{GLIDE_MS, SHRINK_MS, cells_for, land, settled};
use crate::state::{lock, shared};

/// Takt beim Ziehen (ms). Dem Zeiger folgt das Abbild selbst (je Bild); hier wird nur das
/// Ziel ausgewertet.
const STEP_MS: u64 = 8;
const MAX_DRAG: Duration = Duration::from_secs(120);

struct Drag {
    slot: String,
    origin: Origin,
    hwnd: Hwnd,
    size: (i32, i32),
    /// Kachel, aus der das Fenster kam (nur aus dem Raster).
    home: Option<Area>,
    /// Ihre Stelle in `cells`; ohne sie (Fenster lag nicht im Raster der Ablage) kein Umsortieren.
    home_cell: Option<usize>,
    /// Die liegenden Fenster des Blocks ohne das gezogene, in Kachel-Reihenfolge.
    lying: Vec<String>,
    cells: Vec<Area>,
    work: Area,
    scale: f64,
    thumbs: Thumbs,
    /// Hält Ringe und Schatten still, solange ein Fenster aus dem Raster
    /// unterwegs ist: sonst bekämen die Nachbarn ihren eigenen Schatten zurück und rückten
    /// sichtbar um dessen Breite.
    hold: crate::wt_host::FrameHold,
}

fn pause(ms: u32) {
    std::thread::sleep(Duration::from_millis(u64::from(ms)));
}

/// Ziehen beginnen (`standby_grab`). `origin`: `grid`, `left` oder `right`.
pub fn begin(app: &AppHandle, slot: String, origin: &str) {
    let origin = match origin {
        "grid" => Origin::Grid,
        o => match Side::parse(o) {
            Some(side) => Origin::Parked(side),
            None => return,
        },
    };
    let s = shared(app);
    let d = s.desktop.clone();
    let letter = crate::deck::Deck::letter(&slot);
    // Reihenfolge der liegenden Fenster, bevor sich irgendetwas bewegt.
    let (rows, hold): (Vec<String>, crate::wt_host::FrameHold) = {
        let mut deck = lock(&s.deck);
        // Mitten im Kontowechsel wechselt das Fenster: nicht ziehen.
        if deck.wt.is_restarting(&slot) {
            note(format!("Ablage: {slot} zieht gerade auf ein anderes Konto um, Ziehen abgelehnt"));
            return;
        }
        (deck.wt.screen_rows(&letter).0.concat(), deck.wt.frame_hold())
    };
    let (work, scale, thumbs, status, handover, lying) = {
        let mut c = lock(&s.standby);
        let fits = match origin {
            Origin::Grid => !c.parked.contains(&slot),
            Origin::Parked(side) => c.parked.side_of(&slot) == Some(side),
        };
        if !c.enabled || c.drag.is_some() || !fits {
            return;
        }
        let handover = hand_over(&mut c, &slot);
        c.hover = Hover::default();
        c.last_tap = None;
        crate::standby_peek::sync(&mut c, d.clone());
        c.drag = Some(DragScene { slot: slot.clone(), origin, target: Target::Stay, outline: None });
        c.push(app);
        let lying = standby::lying_others(&rows, &c.parked.all(), &slot);
        (c.work, c.scale, c.thumbs.clone(), c.status_of(&slot), handover, lying)
    };
    let app = app.clone();
    std::thread::Builder::new()
        .name("standby-drag".into())
        .spawn(move || {
            handover.wait();
            let handed = handover.handed;
            let light = d.light_theme().unwrap_or(false);
            let Some(pointer) = native::cursor() else { return abort(&app) };
            let found = match origin {
                Origin::Grid => crate::wt_tiles::hwnd_of(d.as_ref(), &slot).and_then(|h| d.frame_rect(h).map(|r| (h, (r.width(), r.height()), Some(area(r))))),
                Origin::Parked(_) if handed => d.find_window(WINDOW_CLASS, &slot).and_then(|h| d.window_rect(h).map(|r| (h, (r.width(), r.height()), None))),
                Origin::Parked(_) => reveal_offscreen(d.as_ref(), &slot).map(|(h, size)| (h, size, None)),
            };
            let Some((hwnd, size, home)) = found else {
                note(format!("Ablage: Fenster von {slot} nicht gefunden, Ziehen abgebrochen"));
                return abort(&app);
            };
            let cells = cells_for(lying.len() + 1, work, scale);
            let home_cell = home.and_then(|h| cell_of(&cells, h));
            let drag = Drag { slot, origin, hwnd, size, home, home_cell, lying, cells, work, scale, thumbs, hold };
            if origin == Origin::Grid {
                drag.hold.store(true, std::sync::atomic::Ordering::SeqCst);
            }
            // Erst das Abbild, dann das Fenster weg: sonst wäre die Kachel ein Bild lang leer.
            let ring = (ring_px(scale) * 2) as i32;
            drag.thumbs.show(ThumbId::Drag, hwnd, rect(standby::thumb_rect(size, pointer, scale)), ring_rgb(status, light), ring);
            drag.thumbs.hide(ThumbId::Peek);
            drag.follow();
            if origin == Origin::Grid {
                let _ = d.place(hwnd, offscreen(d.as_ref(), size));
            }
            let target = drag.track(&app);
            drag.finish(&app, d, target);
        })
        .ok();
}

/// Ohne Fenster kein Zug: Zustand zurücknehmen.
fn abort(app: &AppHandle) {
    let s = shared(app);
    let mut c = lock(&s.standby);
    c.drag = None;
    c.push(app);
}

impl Drag {
    fn half(&self) -> (i32, i32) {
        let r = standby::thumb_rect(self.size, (0, 0), self.scale);
        (r.width(), r.height())
    }

    /// Das Abbild hängt am Zeiger: Griffpunkt oben mittig.
    fn follow(&self) {
        let r = standby::thumb_rect(self.size, (0, 0), self.scale);
        self.thumbs.follow(ThumbId::Drag, self.half(), (r.left, r.top));
    }

    /// Dem Zeiger folgen, bis die Taste los ist. Liefert das Ziel beim Loslassen.
    fn track(&self, app: &AppHandle) -> Target {
        let s = shared(app);
        let t0 = Instant::now();
        let mut target = Target::Stay;
        let mut first = true;
        loop {
            std::thread::sleep(Duration::from_millis(STEP_MS));
            let done = !native::primary_button_down() || t0.elapsed() > MAX_DRAG;
            let Some(pointer) = native::cursor() else { break };
            // Über dem Panel liegt kein Platz des Rasters, auch wenn die Kachel darunter liegt.
            let on_deck = self.origin == Origin::Grid && Covers::of(app).over(pointer);
            let cells: &[Area] = if on_deck { &[] } else { &self.cells };
            let now = standby::drop_target(self.origin, pointer, self.work, self.scale, cells, self.home_cell);
            if now != target || first {
                first = false;
                target = now;
                let outline = match (self.origin, now) {
                    (_, Target::Insert(i)) => self.cells.get(i).copied(),
                    (Origin::Grid, Target::Stay) => self.home,
                    _ => None,
                };
                let dock = {
                    let mut c = lock(&s.standby);
                    if let Some(dr) = c.drag.as_mut() {
                        dr.target = now;
                        dr.outline = outline;
                    }
                    c.push(app);
                    match now {
                        Target::Park(side) => Some((side, c.place_center(side, &self.slot))),
                        _ => None,
                    }
                };
                match dock {
                    // Am Rand dockt das Abbild neben dem freien Platz an.
                    Some((side, center)) => {
                        self.thumbs.glide(ThumbId::Drag, rect(standby::docked_rect(self.size, self.work, side, center, self.scale)), 180);
                    }
                    None => self.follow(),
                }
            }
            if done {
                break;
            }
        }
        target
    }

    fn end(&self, app: &AppHandle) {
        self.hold.store(false, std::sync::atomic::Ordering::SeqCst);
        let s = shared(app);
        let mut c = lock(&s.standby);
        c.drag = None;
        c.push(app);
    }

    fn drop_into_mark(&self, app: &AppHandle, d: &dyn Desktop, side: Side) {
        let center = lock(&shared(app).standby).place_center(side, &self.slot);
        self.thumbs.shrink_away(ThumbId::Drag, rect(standby::mark_seed(self.size, self.work, side, center, self.scale)), SHRINK_MS);
        pause(SHRINK_MS);
        let _ = d.set_visible(self.hwnd, false);
    }

    fn finish(self, app: &AppHandle, d: Arc<dyn Desktop>, target: Target) {
        let s = shared(app);
        let d = d.as_ref();
        match (target, self.origin) {
            (Target::Park(side), _) => {
                self.drop_into_mark(app, d, side);
                {
                    let mut c = lock(&s.standby);
                    c.parked.park(&self.slot, side, crate::now());
                    c.save();
                }
                self.end(app);
                note(format!("Ablage: {} liegt {}", self.slot, side.as_str()));
                sync_host(app);
            }
            (Target::Insert(i), Origin::Grid) => {
                let order = standby::insert_at(&self.lying, &self.slot, i);
                let from = self.home_cell.map_or(0, |h| h + 1);
                note(format!("Raster: {} umsortiert, Platz {from} nach Platz {}", self.slot, i + 1));
                move_to(app, d, &self.thumbs, self.hwnd, &self.slot, &self.cells, &order);
                self.end(app);
            }
            (Target::Insert(i), Origin::Parked(_)) => {
                let Some(cell) = self.cells.get(i).copied() else { return self.end(app) };
                self.hold.store(false, std::sync::atomic::Ordering::SeqCst);
                note(format!("Ablage: {} zurück im Raster (Platz {})", self.slot, i + 1));
                land(app, d, &self.thumbs, self.hwnd, &self.slot, cell, standby::insert_at(&self.lying, &self.slot, i));
            }
            (Target::Stay, Origin::Grid) => {
                if let Some(home) = self.home {
                    self.thumbs.glide(ThumbId::Drag, rect(home), GLIDE_MS);
                    pause(GLIDE_MS + 20);
                    let _ = d.place(self.hwnd, rect(home));
                    settled(d, self.hwnd, home, Duration::from_millis(1000));
                    pause(80);
                }
                self.thumbs.hide(ThumbId::Drag);
                self.end(app);
            }
            (Target::Stay, Origin::Parked(side)) => {
                self.drop_into_mark(app, d, side);
                self.end(app);
            }
        }
    }
}
