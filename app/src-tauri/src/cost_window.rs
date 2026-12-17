//! Wo das Kostenfenster steht: in der freien Kachel neben den Agentenfenstern oder, per
//! Kostentaste, mitten auf dem Monitor unter dem Zeiger.
//!
//! Liegen 5 Agenten als 3 + 2 auf dem Monitor, bleibt rechts unten eine Kachel frei
//! (`wt_gap.rs`). Dort steht dieses Fenster, so groß wie die Kachel, ohne Rahmen, nie
//! aktiv. In der Z-Ordnung liegt es direkt hinter dem vordersten Agentenfenster: holt
//! jemand einen Browser nach vorn, verschwindet es mit den Agenten dahinter; klickt er
//! einen Agenten an, kommt es mit nach vorn. Ohne Lücke (Raster voll, Fenster von Hand
//! verschoben) ist es versteckt.
//!
//! Für diesen Fall gibt es die Kostentaste (`config::COSTS_HOTKEY`): sie klappt das Fenster
//! mitten auf dem Monitor unter dem Zeiger auf, so groß wie eine Kachel im Raster 3 × 2.
//! Nochmal die Taste oder das × oben rechts (`close_costs_popup`) klappt es wieder zu;
//! danach gilt wieder die Lücke.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use deck_core::dock::Area;
use deck_win::effects::Desktop;
use deck_win::{Hwnd, Rect};
use tauri::{AppHandle, Emitter};

use crate::applog::note;
use crate::native;
use crate::ui_windows::{self, COSTS};
use crate::wt_gap::Gap;

/// Zuletzt gesetzte Lage in der Lücke; `None` = dort nicht gezeigt.
static SHOWN: Mutex<Option<Gap>> = Mutex::new(None);
/// Per Taste aufgeklappt: dann legt [`sync`] das Fenster nicht an die Lücke.
static POPUP: AtomicBool = AtomicBool::new(false);
/// Wohin die Taste das Fenster gelegt hat.
static POPUP_AT: Mutex<Option<Area>> = Mutex::new(None);

/// Kostentaste: aufklappen oder, wenn schon auf, wieder zu.
pub fn toggle(app: &AppHandle) {
    if POPUP.load(Ordering::SeqCst) {
        close_popup(app);
    } else {
        open_popup(app);
    }
}

fn open_popup(app: &AppHandle) {
    let raw = ui_windows::raw_hwnd(app, COSTS);
    let Some((x, y)) = native::cursor() else { return };
    let Some(area) = crate::state::shared(app).desktop.work_area(x, y) else { return };
    if raw == 0 {
        return;
    }
    POPUP.store(true, Ordering::SeqCst);
    if let Ok(mut shown) = SHOWN.lock() {
        *shown = None;
    }
    crate::wt_gap::set_filled(None);
    let r = popup_rect(area);
    if let Ok(mut at) = POPUP_AT.lock() {
        *at = Some(r);
    }
    native::show_at(raw, r);
    settle(raw, r, native::show_at);
    let _ = app.emit("deck://costs-popup", true);
    note(format!("Kostenfenster: per Taste aufgeklappt, {}×{}", r.width(), r.height()));
}

/// Taste nochmal oder × im Fenster: zuklappen; der nächste Takt legt es wieder an die
/// Lücke, falls es eine gibt.
pub fn close_popup(app: &AppHandle) {
    if !POPUP.swap(false, Ordering::SeqCst) {
        return;
    }
    native::hide(ui_windows::raw_hwnd(app, COSTS));
    let _ = app.emit("deck://costs-popup", false);
    note("Kostenfenster: zugeklappt");
    crate::poll::wake();
}

/// Ist es gerade per Taste aufgeklappt? (Startwert der Ansicht.)
pub fn popup_open() -> bool {
    POPUP.load(Ordering::SeqCst)
}

/// So groß wie eine Kachel im Raster 3 × 2, mitten im Arbeitsbereich.
fn popup_rect(area: Rect) -> Area {
    let (w, h) = (area.width() / 3, area.height() / 2);
    let left = area.left + (area.width() - w) / 2;
    let top = area.top + (area.height() - h) / 2;
    Area::new(left, top, left + w, top + h)
}

/// Das Fenster an die Lücke `gap` legen oder verstecken. Fasst es nur an, wenn sich Lage
/// oder Nachbar in der Z-Ordnung geändert haben.
pub fn sync(app: &AppHandle, desktop: &dyn Desktop, gap: Option<Gap>) {
    let raw = ui_windows::raw_hwnd(app, COSTS);
    if raw == 0 {
        return;
    }
    if POPUP.load(Ordering::SeqCst) {
        if let Some(r) = POPUP_AT.lock().ok().and_then(|a| *a)
            && native::rect_of(raw).is_some_and(|now| now != r)
        {
            native::show_at(raw, r);
            note("Kostenfenster: Größe nach Wechsel der Skalierung nachgezogen");
        }
        return;
    }
    let Ok(mut shown) = SHOWN.lock() else { return };
    // Die Linie zwischen den Kacheln läuft auch an diesem Fenster entlang.
    crate::wt_gap::set_filled(gap.map(|g| g.rect));
    let Some(g) = gap else {
        if shown.take().is_some() {
            native::hide(raw);
            note("Kostenfenster: keine freie Kachel, versteckt");
        }
        return;
    };
    let r = g.rect;
    let want = Area::new(r.left, r.top, r.right, r.bottom);
    let placed = native::rect_of(raw) == Some(want);
    if *shown == Some(g) && placed && native::is_visible(raw) && right_behind(desktop, Hwnd(raw), &g) {
        return;
    }
    if *shown == Some(g) && !placed {
        note("Kostenfenster: Größe nach Wechsel der Skalierung nachgezogen");
    }
    native::show_behind(raw, want, g.above.0);
    settle(raw, want, |raw, r| native::show_behind(raw, r, g.above.0));
    if shown.is_none_or(|s| s.rect != g.rect) {
        note(format!("Kostenfenster: in der freien Kachel {}×{} bei {},{}", r.width(), r.height(), r.left, r.top));
    }
    *shown = Some(g);
}

/// Liegt `ours` hinter `above`, ohne dass dazwischen etwas über der Lücke liegt? Andere
/// Fenster dazwischen stören nicht, solange sie die Lücke nicht berühren.
fn right_behind(desktop: &dyn Desktop, ours: Hwnd, g: &Gap) -> bool {
    let z = desktop.z_order();
    let (Some(a), Some(o)) = (z.iter().position(|h| *h == g.above), z.iter().position(|h| *h == ours)) else {
        return false;
    };
    a < o && z[a + 1..o].iter().all(|h| desktop.window_rect(*h).is_none_or(|r| !overlaps(r, g.rect)))
}

/// Zieht das Fenster beim Legen auf einen Monitor mit anderer Skalierung, rechnet Windows
/// seine Größe um den Faktor der Skalierungen um (`WM_DPICHANGED`): von 150 % auf 100 %
/// wird es zwei Drittel so groß, zurück ragt es weit über die Kachel hinaus. Darum gleich
/// noch einmal legen, wenn es nicht passt; was danach kommt, fängt der nächste Takt ab.
fn settle(raw: isize, want: Area, place: impl Fn(isize, Area)) {
    if native::rect_of(raw).is_some_and(|now| now != want) {
        place(raw, want);
    }
}

fn overlaps(a: Rect, b: Rect) -> bool {
    a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_popup_is_one_tile_in_the_middle_of_the_work_area() {
        let r = popup_rect(Rect::new(0, 0, 3840, 2112));
        assert_eq!((r.left, r.top, r.width(), r.height()), (1280, 528, 1280, 1056));
        let second = popup_rect(Rect::new(-1920, 0, 0, 1040));
        assert_eq!((second.left, second.top, second.width(), second.height()), (-1280, 260, 640, 520));
    }

    #[test]
    fn only_windows_over_the_gap_come_between() {
        assert!(overlaps(Rect::new(0, 0, 10, 10), Rect::new(5, 5, 20, 20)));
        assert!(!overlaps(Rect::new(0, 0, 10, 10), Rect::new(10, 0, 20, 10)), "bündig ist nicht darüber");
    }
}
