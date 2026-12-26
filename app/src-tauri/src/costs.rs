//! Das Kostenfenster in der App: der Dienst, der die Transcripts liest
//! (`deck_services::costs`), je Takt Ordner und Projektkürzel dafür, die Lücke für das
//! Fenster (`cost_window.rs`) und die Befehle `get_costs` und `close_costs_popup`.
//!
//! Gelesen werden die Ordner `projects` aller Konten (`Deck::account_list`) und was der
//! Server von seinen meldet (`Deck::server_costs`); Tickets
//! erkennt der Dienst mit dem Projektkürzel des Decks (`Deck::ticket_prefix`, ohne
//! Erweiterung leer).

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use deck_core::costs::CostView;
use deck_core::view::DeckView;
use deck_core::wsl::AgentEnv;
use deck_services::costs::{CostService, Gate};
use tauri::{AppHandle, Emitter, Manager};

use crate::deck::Deck;
use crate::second_env::{projects_of, readable};
use crate::state::{lock, shared};
use crate::wt_gap::Gap;

/// Was ein Takt unter der Sperre des Decks für das Kostenfenster sammelt.
pub struct TickInput {
    roots: Vec<PathBuf>,
    prefix: String,
    gap: Option<Gap>,
}

/// Zustand des Kostenfensters, von Tauri verwaltet.
pub struct CostsState {
    service: CostService,
    /// Nummer der zuletzt gesendeten Ansicht (`CostService::view_since`).
    seen: Mutex<u64>,
    /// Zuletzt gesendete Ansicht, für `get_costs`.
    last: Mutex<Option<CostView>>,
}

fn state_of(app: &AppHandle) -> Option<Arc<CostsState>> {
    app.try_state::<Arc<CostsState>>().map(|s| s.inner().clone())
}

/// Läuft der Dienst? Nicht, wenn eine Erweiterung die freie Kachel besitzt.
pub fn active(app: &AppHandle) -> bool {
    app.try_state::<Arc<CostsState>>().is_some()
}

/// Dienst anlegen und starten; der erste Lauf liest schon mit den Ordnern aller Konten.
pub fn start(app: &AppHandle) {
    let s = shared(app);
    let service = {
        let d = lock(&s.deck);
        let service = CostService::new(Arc::new(|msg: &str| crate::applog::note(msg)), gate(d.other.clone()), Some(d.paths.app_dir.join("costs-cache.json")));
        service.set_input(roots(&d), &d.ticket_prefix());
        service
    };
    service.start(crate::poll::wake);
    app.manage(Arc::new(CostsState { service, seen: Mutex::new(0), last: Mutex::new(None) }));
}

/// Den Ordner der zweiten Umgebung nur lesen, solange sie läuft (`second_env::readable`).
fn gate(other: Option<AgentEnv>) -> Gate {
    let guarded = other.and_then(|e| Some((projects_of(&e)?, e)));
    Arc::new(move |root| guarded.as_ref().is_none_or(|(projects, env)| root != projects || readable(env)))
}

/// Die Ordner `projects` aller Konten, das Hauptkonto zuerst, dann die der übrigen Umgebungen.
/// Sie bleiben gleich, auch wenn die Distro steht: jeder Wechsel zählte alles neu.
fn roots(deck: &Deck) -> Vec<PathBuf> {
    let other = deck.other.as_ref().and_then(projects_of);
    deck.account_list().into_iter().map(|a| a.dir.join("projects")).chain(other).chain(deck.server_costs()).collect()
}

/// Unter der Sperre des Decks: Ordner, Kürzel und die freie Kachel.
pub fn tick_input(deck: &mut Deck, view: &DeckView) -> TickInput {
    TickInput { roots: roots(deck), prefix: deck.ticket_prefix(), gap: pick_gap(deck, view) }
}

/// Wo das Fenster stehen soll: in der freien Kachel des Heimat-Blocks, sonst des ersten
/// Blocks, der eine hat. `None` ohne Lücke.
fn pick_gap(deck: &mut Deck, view: &DeckView) -> Option<Gap> {
    let mut letters: Vec<(bool, String)> = view.blocks.iter().filter(|b| b.connected).map(|b| (!b.home, b.letter.clone())).collect();
    letters.sort();
    letters.into_iter().find_map(|(_, l)| deck.wt.gap(&l))
}

/// Ohne Sperre, nach dem Takt: Dienst nachführen, Fenster legen, neue Ansicht senden.
pub fn after_tick(app: &AppHandle, input: TickInput) {
    let Some(st) = state_of(app) else { return };
    st.service.set_input(input.roots, &input.prefix);
    crate::cost_window::sync(app, shared(app).desktop.as_ref(), input.gap);
    let fresh = {
        let mut seen = lock(&st.seen);
        st.service.view_since(*seen).map(|(n, v)| {
            *seen = n;
            v
        })
    };
    if let Some(view) = fresh {
        lock(&st.last).clone_from(&view);
        let _ = app.emit("deck://costs", &view);
    }
}

/// Startwert des Kostenfensters (danach `deck://costs`); `null` vor dem ersten Lauf.
#[tauri::command]
pub async fn get_costs(app: AppHandle) -> Option<CostView> {
    state_of(&app).and_then(|st| lock(&st.last).clone())
}

/// Ist das Fenster per Taste aufgeklappt? (Startwert, danach `deck://costs-popup`.)
#[tauri::command]
pub fn get_costs_popup() -> bool {
    crate::cost_window::popup_open()
}

/// × im aufgeklappten Kostenfenster.
#[tauri::command]
pub async fn close_costs_popup(app: AppHandle) {
    crate::cost_window::close_popup(&app);
}
