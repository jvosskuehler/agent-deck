//! Druck auf Marke, Karte oder Griff (`standby_grab`): Rust folgt dem Zeiger, bis klar ist,
//! ob geklickt, doppelt geklickt oder gezogen wird (`deck_core::standby_press`).
//!
//! Ein Druck auf eine Marke öffnet ihre Karte sofort, auch wenn die Marken noch eingefahren
//! waren. Ein einfacher Klick auf die Karte zeigt den Chat daneben, erst beim Loslassen, damit
//! Ziehen ihn nicht aufblitzen lässt; ein zweiter auf dieselbe Karte tut nichts. Ein
//! Doppelklick auf Marke oder Karte holt den Chat hinter alle, die liegen
//! (`standby_return.rs`). Erst wer die Taste hält und den Zeiger über `DRAG_SLOP` hinaus
//! bewegt, zieht (`standby_drag.rs`).

use std::time::{Duration, Instant};

use deck_core::standby::{Hover, Side};
use deck_core::standby_hover::card_clicked;
use deck_core::standby_press::{Press, Tap, is_double, on_card, press_step};
use tauri::AppHandle;

use crate::applog::note;
use crate::native;
use crate::standby::mono;
use crate::state::{lock, shared};

/// Takt, solange die Taste unten ist (ms).
const STEP_MS: u64 = 8;
/// Länger gehalten, ohne zu ziehen, zählt nicht mehr.
const MAX_PRESS: Duration = Duration::from_secs(120);

/// Druck mit der Haupttaste. `origin`: `grid` (Griff am Fenster), `left` oder `right`.
pub fn begin(app: &AppHandle, slot: String, origin: String) {
    let side = match origin.as_str() {
        "grid" => None,
        o => match Side::parse(o) {
            Some(side) => Some(side),
            None => return,
        },
    };
    let Some(from) = native::cursor() else { return };
    let s = shared(app);
    let (scale, double, card) = {
        let mut c = lock(&s.standby);
        if !c.enabled || c.drag.is_some() || c.returning.is_some() {
            return;
        }
        let mut double = false;
        let card = side.filter(|side| on_card(c.work, *side, from.0, c.scale));
        if let Some(side) = side {
            if c.parked.side_of(&slot) != Some(side) {
                return;
            }
            let tap = Tap { slot: slot.clone(), at: mono(), pos: from };
            double = is_double(c.last_tap.as_ref(), &tap, native::double_click_rule());
            c.last_tap = (!double).then_some(tap);
            if !double && card.is_none() && c.hover.near != Some(side) {
                c.hover = Hover::opened(side, &slot);
                c.push(app);
            }
        }
        (c.scale, double, card)
    };
    if double {
        note(format!("Ablage: Doppelklick auf {slot}"));
        crate::standby_return::back_to_end(app, &slot);
        return;
    }
    let app = app.clone();
    std::thread::Builder::new()
        .name("standby-press".into())
        .spawn(move || {
            let t0 = Instant::now();
            while t0.elapsed() < MAX_PRESS {
                std::thread::sleep(Duration::from_millis(STEP_MS));
                let Some(pointer) = native::cursor() else { return };
                match press_step(from, pointer, native::primary_button_down(), scale) {
                    Press::Holding => {}
                    Press::Click => return card.into_iter().for_each(|side| show_chat(&app, &slot, side)),
                    Press::Drag => return crate::standby_drag::begin(&app, slot, &origin),
                }
            }
        })
        .ok();
}

/// Einfacher Klick auf die Karte: der Chat erscheint daneben.
fn show_chat(app: &AppHandle, slot: &str, side: Side) {
    let s = shared(app);
    let d = s.desktop.clone();
    let mut c = lock(&s.standby);
    if c.drag.is_some() || c.returning.is_some() || c.parked.side_of(slot) != Some(side) {
        return;
    }
    if let Some(h) = card_clicked(&c.hover, side, slot) {
        c.hover = h;
        crate::standby_peek::sync(&mut c, d);
        c.push(app);
    }
}
