//! Die globalen Tasten des Decks, wirksam egal welches Programm vorn ist:
//!
//! - Sprung-Taste (`config::JUMP_HOTKEY`, heute Strg+<): zum Agenten, der am längsten auf
//!   dich wartet (`attention::next_slot`). Überschreibbar über `jump_hotkey`.
//! - Alle nach vorn (`config::FRONT_HOTKEYS`, heute Strg+Shift+<): jedes Agentenfenster als Raster unter die Maus, nochmal = alle
//!   verstecken und zurück (`deck_core::front`). Überschreibbar über `front_hotkeys` (Text oder Liste).
//! - Neuer Agent (`config::NEW_AGENT_HOTKEY`, heute Strg+Alt+N): wie das ＋ im Deck, im
//!   Block des zuletzt benutzten Agenten (`Deck::create_agent_here`). Überschreibbar über
//!   `new_agent_hotkey`.
//! - Vollbild (`config::FULLSCREEN_HOTKEY`, heute Strg+Alt+F): der Agent vorn füllt seinen
//!   Monitor, nochmal = zurück an seinen Platz (`Deck::toggle_fullscreen`). Überschreibbar
//!   über `fullscreen_hotkey`.
//! - Wieder öffnen (`config::REOPEN_CLOSED_HOTKEY`, heute Strg+Shift+T wie im Browser):
//!   der zuletzt geschlossene Chat kommt per `--resume` zurück (`Deck::reopen_closed`).
//!   Gilt nur, solange ein Agentenfenster oder das Deck vorn ist ([`listen_in_agents`]).
//!   Überschreibbar über `reopen_closed_hotkey`.
//! - Kostenfenster (`config::COSTS_HOTKEY`, heute Strg+Alt+D): Tokenkosten je Ticket mitten
//!   auf dem Monitor unter dem Zeiger, nochmal = weg (`cost_window::toggle`). Überschreibbar
//!   über `costs_hotkey`.
//!
//! Leer schaltet eine Taste ab. Ist eine Kombination belegt (etwa vom noch laufenden
//! Python-Deck), versucht es ihr Thread eine Weile und gibt dann auf; das Deck läuft ohne
//! sie weiter.

use std::time::Duration;

use deck_win::hotkey::{GlobalHotkey, HotkeyEvent};
use tauri::AppHandle;

use deck_core::wt::WINDOW_CLASS;

use crate::applog::note;
use crate::state::{lock, shared};
use crate::wt_host::{HostMap, WtHost};

/// Sprung-Taste.
pub fn start(app: &AppHandle, combo: String) {
    listen(app, combo, "Sprung-Taste", |app| lock(&shared(app).deck).jump_to_waiting());
}

/// Alle nach vorn, eine Taste je Kombination.
pub fn start_front(app: &AppHandle, combos: Vec<String>) {
    for combo in combos {
        listen(app, combo, "Alle-nach-vorn-Taste", |app| {
            lock(&shared(app).deck).bring_all_front(crate::native::cursor());
        });
    }
}

/// Neuer Agent.
pub fn start_new_agent(app: &AppHandle, combo: String) {
    listen(app, combo, "Neuer-Agent-Taste", |app| crate::plus_menu::new_agent(app, None));
}

/// Vollbild.
pub fn start_fullscreen(app: &AppHandle, combo: String) {
    listen(app, combo, "Vollbild-Taste", |app| lock(&shared(app).deck).toggle_fullscreen());
}

/// Zuletzt geschlossenen Chat wieder öffnen.
pub fn start_reopen_closed(app: &AppHandle, combo: String, hosts: HostMap) {
    listen_in_agents(app, combo, hosts, "Wieder-öffnen-Taste", |app| lock(&shared(app).deck).reopen_closed(crate::now()));
}

/// Eine Taste, die nur gilt, solange ein Agentenfenster oder das Deck selbst vorn ist;
/// sonst bekommt sie das Programm vorn wie immer (`deck_win::key_hook`).
pub fn listen_in_agents(app: &AppHandle, combo: String, hosts: HostMap, label: &'static str, press: fn(&AppHandle)) {
    let own = std::process::id();
    let wanted = move |fg: Option<deck_win::Hwnd>| {
        fg.is_some_and(|h| {
            deck_win::window::pid_of(h) == Some(own)
                || (deck_win::window::class_of(h) == WINDOW_CLASS && WtHost::slot_of_title(&hosts, &deck_win::window::title_of(h)).is_some())
        })
    };
    listen_where(app, combo, label, wanted, press);
}

/// Eine Taste, die nur gilt, wenn `wanted` das Fenster vorn annimmt. `wanted` läuft im
/// Tastatur-Haken: kurz, und nie auf die Sperre des Decks warten.
pub fn listen_where(app: &AppHandle, combo: String, label: &'static str, wanted: impl Fn(Option<deck_win::Hwnd>) -> bool + Send + 'static, press: fn(&AppHandle)) {
    if combo.trim().is_empty() {
        return;
    }
    let Some(parsed) = deck_win::hotkey::parse(&combo) else {
        note(format!("{label} {combo}: Tastenkombination unbrauchbar"));
        return;
    };
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    let app = app.clone();
    // Der Haken muss sofort antworten: die Arbeit macht ein eigener Thread.
    std::thread::Builder::new()
        .name("agent-key-press".into())
        .spawn(move || {
            for () in rx {
                press(&app);
                crate::poll::nudge(&app);
            }
        })
        .ok();
    std::thread::Builder::new()
        .name("agent-key-hook".into())
        .spawn(move || {
            note(format!("{label} {combo} aktiv (nur in passenden Fenstern)"));
            if let Err(e) = deck_win::key_hook::run(parsed, wanted, move || {
                let _ = tx.send(());
            }) {
                note(format!("{label} {combo}: {e}"));
            }
        })
        .ok();
}

/// Eine globale Taste: `press` bei jedem Druck, danach ein sofortiger Takt. Öffentlich für
/// Erweiterungen (`extension.rs`), die eigene Tasten brauchen.
pub fn listen(app: &AppHandle, combo: String, label: &'static str, press: fn(&AppHandle)) {
    if combo.trim().is_empty() {
        return;
    }
    let app = app.clone();
    std::thread::Builder::new()
        .name("hotkey-listen".into())
        .spawn(move || {
            let (_keep, rx) = match GlobalHotkey::start(&combo, 20, Duration::from_millis(500)) {
                Ok(x) => x,
                Err(e) => {
                    note(format!("{label} {combo}: {e}"));
                    return;
                }
            };
            for ev in rx {
                match ev {
                    HotkeyEvent::Registered => note(format!("{label} {combo} aktiv")),
                    HotkeyEvent::Failed => {
                        note(format!("{label} {combo} belegt, ohne Taste weiter"));
                        return;
                    }
                    HotkeyEvent::Pressed => {
                        press(&app);
                        crate::poll::nudge(&app);
                    }
                }
            }
        })
        .ok();
}
