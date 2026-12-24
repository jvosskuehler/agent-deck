//! Ein Chat kommt aus der Ablage zurück ins Raster: per Doppelklick auf Marke oder Karte und
//! per Taste hinter alle, die liegen; beim Ziehen an den Platz, an dem er losgelassen wird.
//!
//! Wie beim Ziehen fliegt ein Live-Abbild (`deck_win::thumbs`) an den Landeplatz, das echte
//! Fenster kommt darunter, und erst dann rücken die anderen, unter dem Vorhang des Hosts. So
//! steht das Fenster nie einen Moment an seiner alten Stelle oder über den Nachbarn.

use std::sync::Arc;
use std::time::{Duration, Instant};

use deck_core::arrange::{max_cols_for, tile_grid};
use deck_core::dock::Area;
use deck_core::group_shadow::{ring_px, ring_rgb};
use deck_core::standby::{self, Hover};
use deck_core::wt::WINDOW_CLASS;
use deck_win::Hwnd;
use deck_win::effects::Desktop;
use deck_win::thumbs::{ThumbId, Thumbs};
use tauri::AppHandle;

use crate::applog::note;
use crate::standby::{Shelf, area, rect};
use crate::standby_peek::{PAINT, hand_over, reveal_offscreen};
use crate::state::{lock, shared};

/// Gleiten des Abbilds an seinen Platz (ms).
pub(crate) const GLIDE_MS: u32 = 170;
/// Ein Abbild schrumpft in seine Marke (ms).
pub(crate) const SHRINK_MS: u32 = 240;
/// Ein Abbild wächst aus seiner Marke an den Platz im Raster (ms).
const GROW_MS: u32 = 280;

fn pause(ms: u32) {
    std::thread::sleep(Duration::from_millis(u64::from(ms)));
}

/// Die Kacheln eines Rasters mit `n` Fenstern auf der Fläche `work`.
pub(crate) fn cells_for(n: usize, work: Area, scale: f64) -> Vec<Area> {
    let cols = max_cols_for(i64::from(work.width()), scale);
    let grid = (i64::from(work.left), i64::from(work.top), i64::from(work.right), i64::from(work.bottom));
    tile_grid(n as i64, grid, cols).into_iter().map(|c| area(crate::wt_tiles::tile_rect(c, scale))).collect()
}

/// Warten, bis das Fenster auf `cell` liegt (höchstens `max`).
pub(crate) fn settled(d: &dyn Desktop, hwnd: Hwnd, cell: Area, max: Duration) {
    let t0 = Instant::now();
    while t0.elapsed() < max {
        let there = d.frame_rect(hwnd).is_some_and(|r| {
            (r.left - cell.left).abs() <= 3 && (r.top - cell.top).abs() <= 3 && (r.right - cell.right).abs() <= 3 && (r.bottom - cell.bottom).abs() <= 3
        });
        if there {
            return;
        }
        pause(25);
    }
}

/// Das Abbild `ThumbId::Drag` gleitet auf `cell`, das echte Fenster kommt darunter, der Slot
/// verlässt die Ablage, und der Host kachelt den Block in `order` (unter seinem Vorhang, der
/// das Abbild mit abfotografiert). Zuletzt geht das Abbild weg und das Fenster nach vorn.
pub(crate) fn land(app: &AppHandle, d: &dyn Desktop, thumbs: &Thumbs, hwnd: Hwnd, slot: &str, cell: Area, order: Vec<String>) {
    thumbs.glide(ThumbId::Drag, rect(cell), GLIDE_MS);
    pause(GLIDE_MS + 20);
    arrive(app, d, thumbs, hwnd, slot, cell, order);
}

/// Das Abbild steht auf `cell`: Fenster darunter, Slot aus der Ablage, Block neu kacheln.
fn arrive(app: &AppHandle, d: &dyn Desktop, thumbs: &Thumbs, hwnd: Hwnd, slot: &str, cell: Area, order: Vec<String>) {
    let _ = d.place(hwnd, rect(cell));
    // Ein Weglegen kurz davor kann es eben noch versteckt haben.
    let _ = d.set_visible(hwnd, true);
    let s = shared(app);
    {
        let mut c = lock(&s.standby);
        c.take_back(slot);
        c.drag = None;
        c.returning = None;
        c.push(app);
    }
    let shelf = Shelf::of(app);
    {
        let mut deck = lock(&s.deck);
        shelf.hand_to(&mut deck);
        deck.wt.retile_as(&crate::deck::Deck::letter(slot), order);
    }
    crate::poll::nudge(app);
    settled(d, hwnd, cell, Duration::from_millis(2500));
    pause(150);
    thumbs.hide(ThumbId::Drag);
    let _ = d.focus(hwnd);
}

/// Den Chat hinter alle holen, die in seinem Block liegen (Doppelklick, Taste).
pub fn back_to_end(app: &AppHandle, slot: &str) {
    let s = shared(app);
    let d = s.desktop.clone();
    // Mitten im Kontowechsel ist das alte Fenster schon zu und das neue noch nicht da. Nur
    // nachsehen, wenn das Deck frei ist: der Doppelklick soll sofort ankommen.
    if s.deck.try_lock().is_ok_and(|deck| deck.wt.is_restarting(slot)) {
        note(format!("Ablage: {slot} zieht gerade auf ein anderes Konto um, bleibt liegen"));
        return;
    }
    let prep = {
        let mut c = lock(&s.standby);
        let Some(side) = c.parked.side_of(slot).filter(|_| c.enabled && c.drag.is_none() && c.returning.is_none()) else { return };
        let list = c.parked.list(side);
        let center = standby::mark_center(c.work, list.iter().position(|x| x == slot).unwrap_or(0), list.len(), c.scale);
        let handover = hand_over(&mut c, slot);
        c.hover = Hover::hushed();
        c.last_tap = None;
        crate::standby_peek::sync(&mut c, d.clone());
        c.returning = Some(slot.to_string());
        c.push(app);
        (handover, center, side, c.work, c.scale, c.thumbs.clone(), c.status_of(slot), c.parked.all())
    };
    let (handover, center, side, work, scale, thumbs, status, parked) = prep;
    let (app, slot) = (app.clone(), slot.to_string());
    std::thread::Builder::new()
        .name("standby-return".into())
        .spawn(move || {
            // Erst hier aufs Deck warten: die Ablage soll sofort zeigen, dass der Doppelklick ankam.
            let rows: Vec<String> = lock(&shared(&app).deck).wt.screen_rows(&crate::deck::Deck::letter(&slot)).0.concat();
            let order = standby::back_last(&standby::lying_others(&rows, &parked, &slot), &slot);
            handover.wait();
            let light = d.light_theme().unwrap_or(false);
            let found = if handover.handed {
                d.find_window(WINDOW_CLASS, &slot).and_then(|h| d.window_rect(h).map(|r| (h, (r.width(), r.height()))))
            } else {
                reveal_offscreen(d.as_ref(), &slot).inspect(|_| std::thread::sleep(PAINT))
            };
            let cell = cells_for(order.len(), work, scale).last().copied();
            let (Some((hwnd, size)), Some(cell)) = (found, cell) else {
                note(format!("Ablage: Fenster von {slot} nicht gefunden, bleibt liegen"));
                return give_up(&app, d, &slot);
            };
            let (ring, ring_w) = (ring_rgb(status, light), (ring_px(scale) * 2) as i32);
            note(format!("Ablage: {slot} zurück im Raster (hinten, Platz {})", order.len()));
            // Aus der Vorschau heraus fliegt das Bild von dort, sonst wächst es aus der Marke.
            match thumbs.rect(ThumbId::Peek).filter(|_| handover.handed) {
                Some(peek) => {
                    thumbs.show(ThumbId::Drag, hwnd, peek, ring, ring_w);
                    thumbs.hide(ThumbId::Peek);
                    land(&app, d.as_ref(), &thumbs, hwnd, &slot, cell, order);
                }
                None => {
                    thumbs.hide(ThumbId::Peek);
                    thumbs.grow(ThumbId::Drag, hwnd, rect(standby::mark_seed(size, work, side, center, scale)), rect(cell), (ring, ring_w), GROW_MS);
                    pause(GROW_MS + 20);
                    arrive(&app, d.as_ref(), &thumbs, hwnd, &slot, cell, order);
                }
            }
        })
        .ok();
}

/// Ohne Fenster keine Rückkehr: der Slot bleibt liegen, sein Fenster versteckt.
fn give_up(app: &AppHandle, d: Arc<dyn Desktop>, slot: &str) {
    if let Some(h) = d.find_window(WINDOW_CLASS, slot) {
        let _ = d.set_visible(h, false);
    }
    let s = shared(app);
    let mut c = lock(&s.standby);
    c.returning = None;
    c.push(app);
}

/// Den zuletzt Weggelegten per Taste zurückholen.
pub fn back_latest(app: &AppHandle) {
    let slot = {
        let s = shared(app);
        let c = lock(&s.standby);
        c.parked.since.iter().max_by(|a, b| a.1.total_cmp(b.1)).map(|(s, _)| s.clone()).or_else(|| c.parked.all().into_iter().next())
    };
    if let Some(slot) = slot {
        back_to_end(app, &slot);
    }
}
