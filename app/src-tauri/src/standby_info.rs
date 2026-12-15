//! Standby-Ablage: was die Karte je Agent zeigt (Zustand, Titel, Bezüge, Zeilen).
//!
//! Der Takt des Decks bringt es mit (`poll.rs`): die Ablage hat keinen eigenen Blick auf
//! Zustandsdateien und Dienste.

use std::collections::BTreeMap;

use deck_core::standby_view::{SlotInfo, StandbyRow};
use deck_core::view::DeckView;
use tauri::AppHandle;

use crate::state::{lock, shared};

/// Was der Takt des Decks je geparktem Agenten für die Karte mitbringt.
pub struct Note {
    pub slot: String,
    /// Lagebild aus dem Zusammenfassungsdienst (wie im Tooltip der Kachel).
    pub summary: Option<String>,
    /// Die letzte Frage des Nutzers.
    pub prompt: String,
}

/// Text für eine Kartenzeile: einzeilig, höchstens `max` Zeichen.
fn brief(text: &str, max: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max { flat } else { flat.chars().take(max - 1).collect::<String>() + "…" }
}

/// Aus der Deck-Ansicht lernen, was die Karte je Slot zeigt (Zustand, Titel, Bezüge).
pub fn learn(app: &AppHandle, view: &DeckView, notes: &[Note]) {
    let s = shared(app);
    let mut c = lock(&s.standby);
    if !c.enabled {
        return;
    }
    let mut info = BTreeMap::new();
    for t in view.blocks.iter().flat_map(|b| b.tiles.iter()) {
        let refs: Vec<&str> = [t.ticket.as_ref(), t.pr.as_ref()].into_iter().flatten().map(|r| r.text.as_str()).collect();
        let old = c.info.get(&t.slot);
        info.insert(
            t.slot.clone(),
            SlotInfo {
                status: Some(t.status),
                title: t.title.clone().unwrap_or_default(),
                refs: refs.join(" "),
                cache: t.cache.as_ref().map(|k| format!("Cache {}", k.text)),
                rows: rows_of(notes.iter().find(|n| n.slot == t.slot), c.english),
                plan: old.and_then(|o| o.plan.clone()),
                bars: old.map(|o| o.bars.clone()).unwrap_or_default(),
                progress: old.and_then(|o| o.progress),
            },
        );
    }
    c.info = info;
}

/// Die Zeilen der Karte: Lagebild, sonst die letzte Frage.
fn rows_of(note: Option<&Note>, english: bool) -> Vec<StandbyRow> {
    let Some(n) = note else { return Vec::new() };
    let row = |de: &str, en: &str, text: &str, max: usize| StandbyRow {
        label: if english { en } else { de }.to_string(),
        text: brief(text, max),
    };
    let mut rows = Vec::new();
    if let Some(s) = n.summary.as_deref().filter(|s| !s.trim().is_empty()) {
        rows.push(row("Stand", "Status", s, 260));
    }
    if !n.prompt.trim().is_empty() {
        rows.push(row("Zuletzt", "Last", &n.prompt, 110));
    }
    rows
}
