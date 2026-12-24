//! Das freie Panel (Kante `off`) verschieben und an der Ecke zoomen.
//!
//! In Python hatte das schwebende Fenster eine Titelleiste und eine Ecke zum Ziehen
//! (`frameless.py: _undock`, `layout.py: _on_deck_configure`). Das Panel hier ist
//! rahmenlos; die Oberfläche meldet nur, DASS gezogen wird (`panel_drag`), Rust folgt
//! dann dem Zeiger, bis die Taste los ist. So läuft die Bewegung in Bildschirmpixeln,
//! unabhängig von Zoom und Skalierung der Webview, und das Panel wird nie aktiviert.
//! Am Ende werden Lage bzw. Zoom in `deck_settings.json` gemerkt.
//!
//! Angedockt gibt es einen Zug: der Streifen an der Bildschirmkante des offenen Panels
//! schiebt das Deck die Kante entlang (`slide`). Gemerkt wird `dock_along`; der Griff
//! steht danach mittig unter der neuen Lage.

use std::time::{Duration, Instant};

use deck_core::dock::{Area, Edge, HANDLE_LONG};
use deck_core::zoom::zoom_from_drag;
use serde_json::{Value, json};
use tauri::AppHandle;

use crate::dock::relayout;
use crate::native;
use crate::state::{lock, shared};

/// Notbremse: länger zieht niemand, dann gilt die Taste als losgelassen.
const MAX_DRAG: Duration = Duration::from_secs(120);

/// Was gezogen wird.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DragMode {
    /// Das ganze Panel verschieben (leere Fläche des Panels).
    Move,
    /// An der Ecke zoomen.
    Zoom,
    /// Das angedockte Panel die Kante entlang schieben.
    Slide,
}

impl DragMode {
    pub fn parse(s: &str) -> Option<DragMode> {
        match s {
            "move" => Some(DragMode::Move),
            "zoom" => Some(DragMode::Zoom),
            "slide" => Some(DragMode::Slide),
            _ => None,
        }
    }
}

/// Ziehen beginnen. `Move` und `Zoom` nur frei schwebend, `Slide` nur angedockt; läuft
/// schon ein Zug, passiert nichts.
/// `grab` ist die Stelle des Drucks im Panel (CSS-Pixel, `clientX/Y`): daraus wird der
/// Griffpunkt auf dem Bildschirm, nicht aus der Zeigerposition beim Eintreffen des
/// Befehls. Bis dahin ist der Zeiger oft schon ein Stück gewandert, und das Panel hinge
/// sonst um genau dieses Stück hinter ihm.
pub fn begin(app: &AppHandle, mode: DragMode, grab: Option<(f64, f64)>) {
    let s = shared(app);
    let Some(now) = native::cursor() else { return };
    let (rect, zoom0, start) = {
        let mut ctl = lock(&s.dock);
        if (ctl.edge == Edge::Off) == (mode == DragMode::Slide) || ctl.dragging {
            return;
        }
        let p = ctl.place(s.desktop.as_ref());
        ctl.dragging = true;
        if mode != DragMode::Slide {
            // Die Lage steht ab jetzt fest, auch wenn sie bisher nur die Vorgabe war.
            ctl.free = Some((p.rect.left, p.rect.top));
        }
        let k = p.scale * p.zoom;
        let start = grab.map_or(now, |(x, y)| (p.rect.left + (x * k).round() as i32, p.rect.top + (y * k).round() as i32));
        (p.rect, p.zoom, start)
    };
    let app = app.clone();
    std::thread::spawn(move || {
        deck_win::thread_priority::raise_current();
        let t0 = Instant::now();
        let mut last = None;
        loop {
            // Im Takt des Bildschirms: ein Schritt je Bild, keiner doppelt, keiner ausgelassen.
            deck_win::region::wait_frame();
            let done = !native::primary_button_down() || t0.elapsed() > MAX_DRAG;
            let pointer = native::cursor().unwrap_or(start);
            let delta = (pointer.0 - start.0, pointer.1 - start.1);
            if last.replace(delta) != Some(delta) {
                step(&app, mode, rect, zoom0, delta);
            }
            if done {
                break;
            }
        }
        finish(&app, mode);
    });
}

/// Ein Schritt: Lage bzw. Zoom aus dem Zeigerweg seit dem Zugreifen.
fn step(app: &AppHandle, mode: DragMode, rect: Area, zoom0: f64, delta: (i32, i32)) {
    let s = shared(app);
    let mut ctl = lock(&s.dock);
    match mode {
        DragMode::Move => {
            let (x, y) = (rect.left + delta.0, rect.top + delta.1);
            ctl.free = Some((x, y));
            // Während des Zuges ungeklemmt: das Panel darf über Monitorgrenzen wandern.
            let moved = Area::new(x, y, x + rect.width(), y + rect.height());
            // Panel und Schattenbild legt panel_skin gemeinsam.
            let p = ctl.place(s.desktop.as_ref());
            crate::panel_skin::place(ctl.look(s.desktop.as_ref(), p, moved));
        }
        DragMode::Zoom => {
            ctl.zoom_user = zoom_from_drag(zoom0, (rect.width(), rect.height()), delta);
            relayout(app, &s, &mut ctl);
        }
        DragMode::Slide => {
            // Die Panelmitte folgt dem Zeiger; `along` ist der Anfang des Griffs, der
            // mittig darunter steht. Geklemmt wird beim Legen (`panel_rect`).
            let (center, d) = if ctl.edge.vertical() {
                ((rect.top + rect.bottom) / 2, delta.1)
            } else {
                ((rect.left + rect.right) / 2, delta.0)
            };
            let scale = ctl.place(s.desktop.as_ref()).scale;
            ctl.along = Some(center + d - handle_len(scale) / 2);
            relayout(app, &s, &mut ctl);
        }
    }
}

fn handle_len(scale: f64) -> i32 {
    (HANDLE_LONG * scale).round() as i32
}

/// Zug zu Ende: auf die Arbeitsfläche klemmen und merken.
fn finish(app: &AppHandle, mode: DragMode) {
    let s = shared(app);
    let (key, value) = {
        let mut ctl = lock(&s.dock);
        ctl.dragging = false;
        let p = relayout(app, &s, &mut ctl);
        if mode == DragMode::Slide {
            // Aus der geklemmten Lage zurückrechnen: sonst merkte sich ein Zug über den
            // Rand hinaus einen Wert weit draußen.
            let center = if ctl.edge.vertical() { (p.rect.top + p.rect.bottom) / 2 } else { (p.rect.left + p.rect.right) / 2 };
            ctl.along = Some(center - handle_len(p.scale) / 2);
        } else {
            ctl.free = Some((p.rect.left, p.rect.top));
        }
        match mode {
            DragMode::Slide => ("dock_along", json!(ctl.along)),
            DragMode::Move => ("panel_pos", json!([p.rect.left, p.rect.top])),
            DragMode::Zoom => ("panel_zoom", Value::from((ctl.zoom_user * 1000.0).round() / 1000.0)),
        }
    };
    lock(&s.deck).put(key, value);
}
