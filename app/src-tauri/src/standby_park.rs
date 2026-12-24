//! Weglegen per Tastenkürzel: der Agent vorn schrumpft als Abbild in seine Marke.

use std::time::Duration;

use deck_core::group_shadow::{ring_px, ring_rgb};
use deck_core::standby::{self, Side};
use deck_core::wt::WINDOW_CLASS;
use deck_win::Rect;
use deck_win::thumbs::ThumbId;
use tauri::AppHandle;

use crate::applog::note;
use crate::standby::{rect, sync_host};
use crate::standby_peek::offscreen;
use crate::standby_return::SHRINK_MS;
use crate::state::{lock, shared};

/// Weglegen ohne Ziehen (Tastenkürzel): das Abbild des Fensters schrumpft in seine Marke,
/// dann wird das Fenster versteckt und das Raster rückt nach. Läuft schon ein Ziehen oder
/// eine Rückkehr (ihr Abbild ist belegt), geht es ohne Bild.
pub fn park(app: &AppHandle, slot: &str, side: Side) {
    let s = shared(app);
    let d = s.desktop.clone();
    let hwnd = crate::wt_tiles::hwnd_of(d.as_ref(), slot).or_else(|| d.find_window(WINDOW_CLASS, slot));
    let shrink = {
        let mut c = lock(&s.standby);
        if !c.enabled {
            return;
        }
        let free = c.drag.is_none() && c.returning.is_none();
        let shrink = hwnd.filter(|_| free).and_then(|h| d.frame_rect(h).map(|r| (h, r))).map(|(h, r)| {
            let seed = standby::mark_seed((r.width(), r.height()), c.work, side, c.place_center(side, slot), c.scale);
            (h, r, rect(seed), c.thumbs.clone(), c.status_of(slot), c.scale)
        });
        c.parked.park(slot, side, crate::now());
        c.save();
        shrink
    };
    note(format!("Ablage: {slot} liegt {}", side.as_str()));
    let Some((h, frame, seed, thumbs, status, scale)) = shrink else {
        if let Some(h) = hwnd {
            let _ = d.set_visible(h, false);
        }
        return sync_host(app);
    };
    let (app, slot) = (app.clone(), slot.to_string());
    std::thread::Builder::new()
        .name("standby-park".into())
        .spawn(move || {
            let ring = (ring_px(scale) * 2) as i32;
            let light = d.light_theme().unwrap_or(false);
            // Ring außen um den Rahmen: so steht das Bild im ersten Moment genau wie das Fenster.
            let from = Rect::new(frame.left - ring, frame.top - ring, frame.right + ring, frame.bottom + ring);
            thumbs.show(ThumbId::Drag, h, from, ring_rgb(status, light), ring);
            // Erst das Bild, dann das Fenster weg (die DWM zeigt es ein Bild später).
            std::thread::sleep(Duration::from_millis(40));
            let _ = d.place(h, offscreen(d.as_ref(), (frame.width(), frame.height())));
            thumbs.shrink_away(ThumbId::Drag, seed, SHRINK_MS);
            std::thread::sleep(Duration::from_millis(u64::from(SHRINK_MS)));
            // Während das Bild schrumpfte, kann der Agent schon zurückgeholt worden sein.
            let resting = {
                let s = shared(&app);
                let c = lock(&s.standby);
                c.parked.side_of(&slot).is_some() && c.returning.as_deref() != Some(slot.as_str())
            };
            if resting {
                let _ = d.set_visible(h, false);
            }
            sync_host(&app);
        })
        .ok();
}

/// Der Agent vorn: per Taste weglegen.
pub fn park_front(app: &AppHandle, side: Side) {
    let slot = lock(&shared(app).deck).wt.slot_in_front();
    if let Some(slot) = slot {
        park(app, &slot, side);
    }
}
