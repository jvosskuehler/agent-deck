//! Ein Chat wird im Raster an einen anderen Platz gezogen (`deck_core::grid_move`) und dort
//! losgelassen: das Abbild gleitet an den Zielplatz, das Fenster kommt darunter, und alle
//! übrigen ziehen in einem Rutsch nach, auf demselben Weg wie das Umsortieren im Panel
//! (`Deck::reorder_tiles`). Die Kacheln bleiben gleich groß, darum ohne Vorhang.

use std::time::{Duration, Instant};

use deck_core::dock::Area;
use deck_core::grid_move::rows_in;
use deck_win::Hwnd;
use deck_win::effects::Desktop;
use deck_win::thumbs::{ThumbId, Thumbs};
use tauri::AppHandle;

use crate::standby::rect;
use crate::standby_return::{GLIDE_MS, settled};
use crate::state::{lock, shared};

/// So lange wartet das Abbild höchstens, bis alle Fenster an ihren neuen Plätzen liegen.
const SETTLE_MAX: Duration = Duration::from_millis(1500);

fn pause(ms: u32) {
    std::thread::sleep(Duration::from_millis(u64::from(ms)));
}

/// `order`: der Block in der neuen Reihenfolge, `cells` seine Kacheln (gleich viele).
pub(crate) fn move_to(app: &AppHandle, d: &dyn Desktop, thumbs: &Thumbs, hwnd: Hwnd, slot: &str, cells: &[Area], order: &[String]) {
    let Some(cell) = order.iter().position(|s| s == slot).and_then(|i| cells.get(i)).copied() else { return };
    thumbs.glide(ThumbId::Drag, rect(cell), GLIDE_MS);
    pause(GLIDE_MS + 20);
    // Erst das Fenster unter das Abbild: das Kacheln nimmt den Monitor des ersten Fensters der
    // Reihenfolge, und das gezogene läge sonst noch außerhalb aller Monitore.
    let _ = d.place(hwnd, rect(cell));
    let s = shared(app);
    {
        let mut c = lock(&s.standby);
        c.drag = None;
        c.push(app);
    }
    let hold = {
        let mut deck = lock(&s.deck);
        deck.move_in_grid(&crate::deck::Deck::letter(slot), order, rows_in(cells, order));
        deck.wt.frame_hold()
    };
    crate::poll::nudge(app);
    let t0 = Instant::now();
    for (other, cell) in order.iter().zip(cells) {
        if let Some(h) = crate::wt_tiles::hwnd_of(d, other) {
            settled(d, h, *cell, SETTLE_MAX.saturating_sub(t0.elapsed()));
        }
    }
    // Ringe und Schatten stehen an den neuen Plätzen, bevor das Abbild mit seinem Ring geht.
    crate::border_layers::catch_up(&hold, &std::thread::sleep);
    thumbs.hide(ThumbId::Drag);
    let _ = d.focus(hwnd);
}
