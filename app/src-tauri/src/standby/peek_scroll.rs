//! Scrollen in der Vorschau eines weggelegten Chats (`deck_core::peek_wheel`): das Mausrad
//! über dem Vorschaubild geht an das Fenster dahinter, das außerhalb aller Monitore steht.
//! Das Bild selbst lässt Klicks und Rad durch (`thumbs_window`). Darum fängt der Maus-Haken
//! (`autoscroll.rs`) das Rad ab, und für das Touchpad, dessen Scrollen kein Haken sicher
//! sieht, liegt solange ein eigenes Fenster über der Vorschau (`deck_win::wheel_cover`).

use std::sync::{Mutex, OnceLock};

use deck_core::dock::Area;
use deck_core::peek_wheel::PeekWheel;
use deck_win::mouse_hook;
use deck_win::wheel_cover::WheelCover;
use deck_win::{Hwnd, Rect};

use crate::applog::note;

struct Target {
    wheel: PeekWheel,
    hwnd: Hwnd,
    /// Ein Punkt im Terminal des Fensters, wohin das Rad zielt.
    at: (i32, i32),
}

static TARGET: Mutex<Option<Target>> = Mutex::new(None);

fn target() -> std::sync::MutexGuard<'static, Option<Target>> {
    TARGET.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Das Abdeckfenster, beim ersten Gebrauch angelegt. Ohne bleibt das Scrollen per Maus-Haken.
fn cover() -> Option<WheelCover> {
    static COVER: OnceLock<Option<WheelCover>> = OnceLock::new();
    *COVER.get_or_init(|| {
        WheelCover::start(|delta, at| {
            on_wheel(delta, at);
        })
        .map_err(|e| note(format!("Vorschau: Abdeckung fürs Touchpad-Scrollen nicht verfügbar: {e}")))
        .ok()
    })
}

/// Die Vorschau steht auf `area` und zeigt `hwnd`, das gerade auf `window` liegt.
pub fn aim(area: Rect, hwnd: Hwnd, window: Rect) {
    let at = ((window.left + window.right) / 2, (window.top + window.bottom) / 2);
    *target() = Some(Target { wheel: PeekWheel::new(Area::new(area.left, area.top, area.right, area.bottom)), hwnd, at });
    if let Some(c) = cover() {
        c.cover(area);
    }
}

/// Die Vorschau geht zu oder ihr Fenster wird übergeben: zurück ans Ende. Das Rad geht vor
/// dem Verstecken in die Schlange des Fensters, das Terminal führt es danach noch aus.
pub fn release() {
    if let Some(c) = cover() {
        c.uncover();
    }
    let Some(t) = target().take() else { return };
    let back = t.wheel.back_to_end();
    if back != 0 {
        let _ = mouse_hook::wheel_delta(t.hwnd, back, t.at);
    }
}

/// Aus dem Maus-Haken oder dem Abdeckfenster: gehört das Rad bei `at` der Vorschau, geht es
/// an ihr Fenster und nicht an das Fenster unter der Maus (`true` = geschluckt).
pub fn on_wheel(delta: i32, at: (i32, i32)) -> bool {
    let mut guard = target();
    let Some(t) = guard.as_mut() else { return false };
    if !t.wheel.take(at, delta) {
        return false;
    }
    mouse_hook::wheel_delta(t.hwnd, delta, t.at).is_ok()
}
