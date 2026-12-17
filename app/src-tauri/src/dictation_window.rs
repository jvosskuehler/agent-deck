//! Die kleine Anzeige beim Diktieren (`#/dictation`): unten in der Mitte des Agenten, über
//! seinem Eingabefeld. Nie aktiv und für die Maus durchlässig; sie liegt in der Z-Ordnung
//! direkt über dem Agenten, nicht über anderen Programmen.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use deck_core::dock::Area;
use deck_win::Hwnd;
use serde::Serialize;
use tauri::{AppHandle, Emitter};

use crate::native;
use crate::state::shared;
use crate::ui_windows;
use crate::ui_windows::DICTATION;

/// CSS-Pixel; die Pille darin ist so breit wie ihr Inhalt.
const SIZE: (f64, f64) = (420.0, 44.0);
/// Abstand zum unteren Rand des Agenten: Eingabefeld und Infozeile bleiben frei.
const BOTTOM: f64 = 138.0;
const FLASH: Duration = Duration::from_millis(3500);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    Idle,
    Listening,
    Writing,
    Polishing,
    Connecting,
    Message,
}

#[derive(Debug, Clone, Serialize)]
struct View<'a> {
    phase: Phase,
    level: f32,
    polish: bool,
    text: &'a str,
}

/// Fenster des Agenten, an dem die Anzeige gerade hängt.
static AGENT: Mutex<Option<Hwnd>> = Mutex::new(None);
/// Zählt jede neue Anzeige, damit ein altes Ausblenden keine neue trifft.
static TURN: AtomicU64 = AtomicU64::new(0);

fn send(app: &AppHandle, view: &View) {
    let _ = app.emit_to(DICTATION, "deck://dictation", view);
}

fn place(agent: deck_win::Rect, scale: f64) -> Area {
    let (w, h) = ((SIZE.0 * scale).round() as i32, (SIZE.1 * scale).round() as i32);
    let left = (agent.left + agent.right - w) / 2;
    let bottom = agent.bottom - (BOTTOM * scale).round() as i32;
    Area::new(left, bottom - h, left + w, bottom)
}

pub fn show(app: &AppHandle, phase: Phase, polish: bool) {
    put(app, &View { phase, level: 0.0, polish, text: "" });
}

/// Eine Meldung für ein paar Sekunden.
pub fn flash(app: &AppHandle, text: &str) {
    put(app, &View { phase: Phase::Message, level: 0.0, polish: false, text });
    let turn = TURN.load(Ordering::Relaxed);
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(FLASH);
        if TURN.load(Ordering::Relaxed) == turn {
            hide(&app);
        }
    });
}

/// Dem Agenten nach: verschoben, oder nach einem Fensterwechsel wieder über der Anzeige.
pub fn follow(app: &AppHandle) {
    let desktop = shared(app).desktop.clone();
    let Ok(agent) = AGENT.lock() else { return };
    let Some(hwnd) = *agent else { return };
    if let Some(rect) = desktop.window_rect(hwnd) {
        native::show_above(ui_windows::raw_hwnd(app, DICTATION), place(rect, desktop.scale_of(hwnd)), hwnd.0);
    }
}

pub fn level(app: &AppHandle, level: f32, polish: bool) {
    send(app, &View { phase: Phase::Listening, level, polish, text: "" });
}

pub fn hide(app: &AppHandle) {
    TURN.fetch_add(1, Ordering::Relaxed);
    send(app, &View { phase: Phase::Idle, level: 0.0, polish: false, text: "" });
    native::hide(ui_windows::raw_hwnd(app, DICTATION));
    if let Ok(mut a) = AGENT.lock() {
        *a = None;
    }
}

fn put(app: &AppHandle, view: &View) {
    TURN.fetch_add(1, Ordering::Relaxed);
    send(app, view);
    let raw = ui_windows::raw_hwnd(app, DICTATION);
    let desktop = shared(app).desktop.clone();
    let Ok(mut agent) = AGENT.lock() else { return };
    let Some(hwnd) = agent.or_else(|| desktop.foreground().map(|w| w.hwnd)) else { return };
    let Some(rect) = desktop.window_rect(hwnd) else { return };
    let want = place(rect, desktop.scale_of(hwnd));
    if *agent == Some(hwnd) && native::is_visible(raw) && native::rect_of(raw) == Some(want) {
        return;
    }
    native::set_click_through(raw, true);
    native::show_above(raw, want, hwnd.0);
    // Monitor mit anderer Skalierung: Tauri rechnet die Größe um, also noch einmal legen.
    if native::rect_of(raw).is_some_and(|now| now != want) {
        native::show_above(raw, want, hwnd.0);
    }
    *agent = Some(hwnd);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_sits_centred_above_the_prompt_field_at_every_scale() {
        let a = place(deck_win::Rect::new(0, 0, 1200, 900), 1.0);
        assert_eq!((a.left, a.right, a.bottom, a.height()), (390, 810, 762, 44));
        let b = place(deck_win::Rect::new(-1920, 0, 0, 1080), 1.5);
        assert_eq!((b.left + b.right, b.width(), b.bottom), (-1920, 630, 873));
    }
}
