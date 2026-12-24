//! Griff am Agentenfenster (`deck_core::standby_grip`): in welcher freien Griffzone der Zeiger
//! steht und welche Fenster des Decks gerade über den Agenten liegen.
//!
//! `Desktop::solid_windows` übergeht die eigenen Fenster des Decks. Darum fragt der Takt sie
//! hier einzeln ab: ohne das erschien der Griff auf dem ausgeklappten Panel.

use std::sync::atomic::Ordering;

use deck_core::dock::Area;
use deck_core::standby_grip::{grip_covered, grip_zone};
use deck_win::Hwnd;
use deck_win::effects::Desktop;
use tauri::AppHandle;

use crate::account_list::ACCOUNTS;
use crate::native;
use crate::state::shared;
use crate::ui_windows::{HANDLE, KEYS, PANEL, SETTINGS, TICKET, TOOLTIP, raw_hwnd};

/// Fenster des Decks, die über einem Agentenfenster liegen können. Der Griff des Panels
/// zählt nur unter dem Zeiger: seine Kapsel sitzt 3 px unter der Kante, die des Fenstergriffs
/// darunter, und sein Fenster deckte sonst die Griffzone des Fensters in der Mitte ganz ab.
const COVERING: [&str; 6] = [PANEL, TOOLTIP, ACCOUNTS, SETTINGS, TICKET, KEYS];

/// Was vom Deck gerade über den Agenten liegt.
pub(crate) struct Covers {
    areas: Vec<Area>,
    handle: Option<Area>,
    /// Ein Kontextmenü des Panels ist offen: es liegt irgendwo, der Zeiger gehört ihm.
    menu: bool,
}

impl Covers {
    /// Wird vor dem Sperren der Ablage gelesen (fragt Tauri nach den Fenstern).
    pub(crate) fn of(app: &AppHandle) -> Covers {
        let shown = |label: &str| Some(raw_hwnd(app, label)).filter(|h| native::is_visible(*h)).and_then(native::rect_of);
        let areas = COVERING.iter().filter_map(|l| shown(l)).collect();
        Covers { areas, handle: shown(HANDLE), menu: shared(app).menu_open.load(Ordering::SeqCst) }
    }

    /// Steht der Zeiger auf einem Fenster des Decks?
    pub(crate) fn over(&self, (x, y): (i32, i32)) -> bool {
        self.menu || self.areas.iter().chain(&self.handle).any(|a| a.contains(x, y, 0))
    }
}

/// Slot und Fläche des Fensters, in dessen Griffzone der Zeiger steht, wenn weder ein fremdes
/// noch ein Fenster des Decks davor liegt.
pub(crate) fn free_zone_at(wins: &[(String, Hwnd, Area)], scale: f64, d: &dyn Desktop, covers: &Covers, p: (i32, i32)) -> Option<(String, Area)> {
    if covers.over(p) {
        return None;
    }
    let (slot, hwnd, a) = wins.iter().find(|(_, _, a)| grip_zone(*a, scale).contains(p.0, p.1, 0))?;
    if grip_covered(*a, p, &covers.areas, scale) {
        return None;
    }
    let top = d.solid_windows().into_iter().find(|(_, r)| r.contains(p.0, p.1))?;
    (top.0 == *hwnd).then(|| (slot.clone(), *a))
}
