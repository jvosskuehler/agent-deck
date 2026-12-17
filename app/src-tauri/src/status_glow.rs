//! Der Schein über den Agentenfenstern (`deck_core::status_glow`): je Agent mit bekanntem
//! Zustand ein durchklickbares Fenster direkt ÜBER seinem Terminal, das den Zustand von den
//! Kanten nach innen leuchten lässt. Geplant in `crate::group_shadow::ShadowWatch::step`,
//! gezeigt im Rahmen-Thread (`crate::border_layers::start`).
//!
//! Je Agent ein eigenes Fenster: der Schein muss mit seinem Fenster hinter einem fremden
//! verschwinden.

use std::collections::HashMap;

use deck_core::arrange::Area;
use deck_core::group_shadow::shifted;
use deck_core::status_glow::render_glow;
use deck_win::shadow_window::ShadowWindow;
use deck_win::{Hwnd, Rect};

use crate::applog::note;

/// Der Schein über einem Agentenfenster.
#[derive(Clone, Debug, PartialEq)]
pub struct Glow {
    pub hwnd: Hwnd,
    /// Die Kachel bis an die Naht (`deck_core::status_glow::glow_area`).
    pub rect: Area,
    pub rgb: u32,
    /// 1 = voll; ein ruhender Agent leuchtet schwächer.
    pub strength: f64,
    /// Weite nach innen in Pixeln (`deck_core::status_glow::glow_px`).
    pub blur: i64,
    pub scale: f64,
}

impl Glow {
    fn area(&self) -> Rect {
        let r = self.rect;
        Rect::new(r.0 as i32, r.1 as i32, r.2 as i32, r.3 as i32)
    }

    /// Ist `next` dasselbe Bild, nur verschoben? Dann zieht es mit.
    fn moves_to(&self, next: &Glow) -> bool {
        (self.rgb, self.strength, self.blur, self.scale) == (next.rgb, next.strength, next.blur, next.scale)
            && shifted(&[self.rect], &[next.rect]).is_some()
    }

    fn image(&self) -> Vec<u8> {
        let (w, h) = (self.rect.2 - self.rect.0, self.rect.3 - self.rect.1);
        render_glow(w, h, self.blur, self.scale, self.rgb, self.strength)
    }
}

/// Die Scheinfenster, eines je Agentenfenster mit Schein, jedes direkt davor.
#[derive(Default)]
pub struct GlowLayer {
    windows: HashMap<Hwnd, (ShadowWindow, Option<Glow>)>,
    failed: bool,
}

impl GlowLayer {
    /// Die Fenster auf den Stand von `glows` bringen. Gemalt wird nur, was sich geändert
    /// hat; das Bild eines geschlossenen oder minimierten Fensters verschwindet.
    pub fn apply(&mut self, glows: &[Glow]) {
        self.windows.retain(|h, _| glows.iter().any(|g| g.hwnd == *h));
        for glow in glows {
            if let std::collections::hash_map::Entry::Vacant(slot) = self.windows.entry(glow.hwnd) {
                match ShadowWindow::new_glow() {
                    Ok(w) => {
                        slot.insert((w, None));
                    }
                    Err(e) => {
                        self.fail(format!("Schein nicht verfügbar: {e}"));
                        continue;
                    }
                }
            }
            let Some((window, shown)) = self.windows.get_mut(&glow.hwnd) else { continue };
            if shown.as_ref() == Some(glow) {
                continue;
            }
            let rect = glow.area();
            let under = window.slot_in_front_of(glow.hwnd);
            let paint = |window: &mut ShadowWindow| window.show(rect, &glow.image(), under);
            let done = if shown.as_ref().is_some_and(|s| s.moves_to(glow)) {
                window.move_to(rect, under).or_else(|_| paint(window))
            } else {
                paint(window)
            };
            match done {
                Ok(()) => *shown = Some(glow.clone()),
                Err(e) => self.fail(format!("Schein: {e}")),
            }
        }
    }

    /// Vor dem Neumalen: jedes Bild, dessen Fenster anders liegt und das nicht einfach
    /// mitziehen kann, sofort wegnehmen, wie `crate::border_layers::RingLayer::hide_stale`.
    pub fn hide_stale(&mut self, glows: &[Glow]) {
        for glow in glows {
            let Some((window, shown)) = self.windows.get_mut(&glow.hwnd) else { continue };
            if shown.as_ref().is_some_and(|old| old.rect != glow.rect && !old.moves_to(glow)) {
                window.hide();
                *shown = None;
            }
        }
    }

    /// Liegt jedes Bild noch direkt vor seinem Fenster? Ein Klick holt das Terminal nach
    /// vorn und damit über seinen Schein.
    pub fn keep_in_front(&mut self) {
        for (hwnd, (window, shown)) in self.windows.iter_mut() {
            if shown.is_some() && !window.is_in_front_of(*hwnd) {
                let under = window.slot_in_front_of(*hwnd);
                let _ = window.restack(under);
            }
        }
    }

    fn fail(&mut self, text: String) {
        if !self.failed {
            self.failed = true;
            note(text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_same_image_at_another_place_is_moved_instead_of_painted() {
        let a = Glow { hwnd: Hwnd(5), rect: (100, 100, 300, 200), rgb: 0x4F86C6, strength: 1.0, blur: 28, scale: 1.0 };
        assert!(a.moves_to(&Glow { rect: (500, 100, 700, 200), ..a.clone() }));
        assert!(!a.moves_to(&Glow { strength: 0.6, ..a.clone() }));
        assert!(!a.moves_to(&Glow { rgb: 0x4FA36A, ..a.clone() }));
        assert!(!a.moves_to(&Glow { rect: (500, 100, 800, 200), ..a.clone() }), "andere Größe");
    }
}
