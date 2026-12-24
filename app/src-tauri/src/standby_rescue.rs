//! Ablage abgeschaltet, aber noch belegt: die Fenster zurückgeben.
//!
//! Ein weggelegtes Fenster ist versteckt, und zurück holen es nur die Marken am Rand. Ohne
//! den Schalter gibt es keine Marken: was dann noch in `standby.json` steht, bliebe für
//! immer unsichtbar, während der Agent weiterläuft. Darum zeigt das Deck beim Start jedes
//! solche Fenster wieder und leert die Ablage. Kacheln muss hier niemand: der Host kennt
//! ohne Schalter keine geparkten Slots und legt jedes sichtbare Fenster ins Raster.
//!
//! Im Betrieb dasselbe für einen einzelnen Slot, dessen Agent nicht mehr lebt ([`reap`]).

use std::collections::BTreeSet;

use deck_core::standby::Parked;
use deck_core::wt::WINDOW_CLASS;
use deck_win::effects::Desktop;
use tauri::AppHandle;

use crate::applog::note;
use crate::standby::sync_host;
use crate::state::{lock, shared};

/// Alle weggelegten Fenster wieder zeigen und die Ablage leeren. `None` = es lag nichts
/// darin (nichts zu speichern), sonst die Zahl der Fenster, die wieder zu sehen sind.
pub fn release_all(d: &dyn Desktop, parked: &mut Parked) -> Option<usize> {
    let slots = parked.all();
    if slots.is_empty() {
        return None;
    }
    let mut shown = 0;
    for slot in &slots {
        // Ein Slot ohne Fenster (Agent inzwischen beendet) fliegt nur aus der Liste.
        if let Some(h) = d.find_window(WINDOW_CLASS, slot) {
            let _ = d.set_visible(h, true);
            shown += 1;
        }
    }
    *parked = Parked::default();
    Some(shown)
}

/// Geparkte Slots ohne lebenden Agenten vergessen. War der Zustandsordner einen
/// Moment nicht lesbar, passiert nichts: sonst leerte ein
/// Lesefehler die Ablage, und die versteckten Fenster holte nichts mehr zurück. Wer gerade
/// neu startet (Kontowechsel, Fortsetzen nach Absturz), hat kurz keine Shell und bleibt.
pub fn reap(app: &AppHandle) {
    let s = shared(app);
    let parked = lock(&s.standby).parked.all();
    if parked.is_empty() {
        lock(&s.deck).restore.unpark.clear();
        return;
    }
    let (alive, renamed): (BTreeSet<String>, Vec<String>) = {
        let mut deck = lock(&s.deck);
        let mut alive: BTreeSet<String> = deck.wt.alive_slots().into_keys().collect();
        if alive.is_empty() && !deck.wt.nobody_alive() {
            return;
        }
        alive.extend(parked.into_iter().filter(|p| deck.wt.is_restarting(p)));
        alive.extend(deck.held_for_resume());
        (alive, std::mem::take(&mut deck.restore.unpark))
    };
    let d = s.desktop.clone();
    let (gone, renamed): (Vec<String>, Vec<String>) = {
        let mut c = lock(&s.standby);
        let renamed: Vec<String> = renamed.into_iter().filter(|r| c.parked.unpark(r)).collect();
        let gone: Vec<String> = c.parked.all().into_iter().filter(|x| !alive.contains(x)).collect();
        if c.parked.retain_alive(&alive) || !renamed.is_empty() {
            c.save();
        }
        (gone, renamed)
    };
    if !renamed.is_empty() {
        note(format!("Ablage: {} ging unter neuem Namen sichtbar auf und ist entfernt", renamed.join(", ")));
    }
    if gone.is_empty() && renamed.is_empty() {
        return;
    }
    // Steht das Fenster doch noch (Shell tot, Fenster offen), soll es wieder zu sehen sein.
    for slot in &gone {
        if let Some(h) = d.find_window(WINDOW_CLASS, slot) {
            let _ = d.set_visible(h, true);
        }
    }
    if !gone.is_empty() {
        note(format!("Ablage: {} lebt nicht mehr und ist entfernt", gone.join(", ")));
    }
    sync_host(app);
}
