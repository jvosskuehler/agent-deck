//! Der Takt: alle 400 ms das Deck einmal durchrechnen (`Deck::tick`) und die Ansicht
//! nur bei Änderung als `deck://view` schicken. Eine Aktion (Klick, Menü) stößt den
//! nächsten Takt sofort an (`nudge`), damit die Kachel nicht bis zu 400 ms nachhinkt.
//!
//! Regel für alle Hintergrund-Threads: nie eine blockierende Tauri-Abfrage stellen,
//! während ein Mutex des Decks gehalten wird; der Hauptthread wartet nie auf unsere
//! Mutexe (alle Befehle laufen asynchron), so kann sich nichts im Kreis blockieren.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use deck_core::config::POLL_MS;
use tauri::{AppHandle, Emitter};

use deck_services::heartbeat::Beater;

use crate::native;
use crate::state::{lock, shared};
use crate::tooltip;
use crate::ui_windows::{SETTINGS, TICKET, raw_hwnd};

static NUDGE: OnceLock<Mutex<Sender<()>>> = OnceLock::new();

/// Den nächsten Takt sofort auslösen.
pub fn nudge(_app: &AppHandle) {
    wake();
}

/// Dasselbe ohne App-Handle (für die Rückrufe der Dienste).
pub fn wake() {
    if let Some(tx) = NUDGE.get() {
        let _ = lock(tx).send(());
    }
}

/// Hat ein Dialog des Decks den Fokus? Dann fokussiert das Deck keinen neuen Agenten.
fn modal(app: &AppHandle) -> bool {
    // Win32 statt Tauri: dessen Abfragen laufen über den Hauptthread, dreimal je Takt.
    let visible = |label| native::is_visible(raw_hwnd(app, label));
    let focused = |label| deck_win::focus::foreground_hwnd().is_some_and(|h| h.0 == raw_hwnd(app, label));
    visible(TICKET) || (visible(SETTINGS) && focused(SETTINGS))
}

/// Einen Takt rechnen und senden. Auch direkt aufrufbar (Start, nach Befehlen).
pub fn tick(app: &AppHandle, beater: &mut Beater) {
    let s = shared(app);
    let modal = modal(app);
    let now = crate::now();
    let parked = crate::standby::parked_set(app);
    let costs_on = crate::costs::active(app);
    let (mut view, app_dir, ext, notes, settings, costs) = {
        let mut d = lock(&s.deck);
        d.modal = modal;
        for slot in crate::seen_by_use::take() {
            d.mark_read_at(&slot, now);
        }
        let v = d.tick(now);
        // Anmeldung eines Kontos durch oder neue Zahlen: das Einstellungsfenster zieht nach.
        let settings = d.accounts_changed().then(|| d.settings_view());
        // Zustand je Slot für den Schein um die Agentenfenster.
        if let Ok(mut m) = crate::group_shadow::statuses().write() {
            *m = v.blocks.iter().flat_map(|b| b.tiles.iter()).map(|t| (t.slot.clone(), t.status)).collect();
        }
        tooltip::refresh(app, &d);
        // Für die Karten der Ablage: Lagebild und letzte Frage je geparktem Agenten (fehlt
        // das Lagebild, wird es angestoßen und kommt über den Takt nach).
        let notes: Vec<crate::standby_info::Note> = parked
            .iter()
            .map(|slot| {
                let st = d.state_of(slot);
                let field = |k: &str| st.and_then(|s| s.get(k)).and_then(|v| v.as_str()).unwrap_or("").to_string();
                let sid = field("session_id");
                let summary = d.services.summary(&sid);
                if summary.is_none() && !sid.is_empty() {
                    d.services.request_info(&sid, &field("cwd"), d.lang, true);
                }
                crate::standby_info::Note { slot: slot.clone(), summary, prompt: field("prompt") }
            })
            .collect();
        // Kostenfenster: Ordner der Konten, Projektkürzel und die freie Kachel daneben.
        let costs = costs_on.then(|| crate::costs::tick_input(&mut d, &v));
        (v, d.paths.app_dir.clone(), d.ext.clone(), notes, settings, costs)
    };
    if let Some(settings) = settings {
        let _ = app.emit("deck://settings", &settings);
    }
    // Die Ablage lernt aus der vollen Ansicht; im Deck stehen geparkte Agenten nicht mehr,
    // ihre Kachel ist die Marke am Rand.
    crate::standby_info::learn(app, &view, &notes);
    if !parked.is_empty() {
        for b in &mut view.blocks {
            b.tiles.retain(|t| !parked.contains(&t.slot));
        }
    }
    let changed = {
        let mut last = lock(&s.last_view);
        if last.as_ref() == Some(&view) {
            false
        } else {
            *last = Some(view.clone());
            true
        }
    };
    if changed {
        let _ = app.emit("deck://view", &view);
    }
    if let Some(costs) = costs {
        crate::costs::after_tick(app, costs);
    }
    for e in ext.iter() {
        e.after_tick(app);
    }
    // Dunkel nur, wenn auch Windows dunkel ist: offene Agentenfenster folgen nach dem
    // Neuladen ihrer Einstellungen Windows, nicht dem festen Thema des Decks.
    let dark = s.desktop.light_theme() == Some(false) && deck_win::focus::apps_use_light_theme() == Some(false);
    crate::wt_sharp::follow(!dark);
    // Lebenszeichen (`instance_guard`): bezeugt, dass der Takt läuft.
    beater.tick(&app_dir, now);
}

pub fn start(app: &AppHandle) {
    let mut beater = Beater::default();
    let (tx, rx): (Sender<()>, Receiver<()>) = channel();
    let _ = NUDGE.set(Mutex::new(tx));
    let app = app.clone();
    std::thread::Builder::new()
        .name("poll".into())
        .spawn(move || {
            loop {
                tick(&app, &mut beater);
                // Mehrere Anstöße auf einmal zählen als einer.
                if rx.recv_timeout(Duration::from_millis(POLL_MS)).is_ok() {
                    while rx.try_recv().is_ok() {}
                }
            }
        })
        .ok();
}
