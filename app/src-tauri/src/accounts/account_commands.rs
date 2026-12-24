//! Die Befehle der Oberfläche zu den Konten (docs/IPC.md, Tabelle „Befehle“). Was sie
//! tun, steht in `accounts.rs`; hier nur der Weg dorthin und zurück: Deck sperren,
//! ausführen, den neuen Stand an Einstellungsfenster und Panel schicken.
//!
//! Ein abgelehnter Befehl antwortet mit einem Satz in der Sprache des Decks.

use tauri::{AppHandle, Emitter};

use crate::deck::Deck;
use crate::poll;
use crate::state::{lock, shared};

type Res<T> = Result<T, String>;

/// `run` unter der Sperre des Decks ausführen; danach bekommen das Einstellungsfenster
/// (`deck://settings`) und das Panel (nächster Takt sofort) den neuen Stand.
fn with_deck<T>(app: &AppHandle, run: impl FnOnce(&mut Deck) -> Res<T>) -> Res<T> {
    let s = shared(app);
    let (out, view) = {
        let mut d = lock(&s.deck);
        let out = run(&mut d);
        (out, d.settings_view())
    };
    let _ = app.emit("deck://settings", &view);
    poll::nudge(app);
    out
}

#[tauri::command]
pub async fn set_default_account(app: AppHandle, id: String) -> Res<()> {
    with_deck(&app, |d| d.set_default_account(&id))
}

#[tauri::command]
pub async fn set_agent_account(app: AppHandle, slot: String, id: Option<String>) -> Res<()> {
    with_deck(&app, |d| d.set_agent_account(&slot, id.as_deref()))
}

#[tauri::command]
pub async fn move_agent_now(app: AppHandle, slot: String) -> Res<()> {
    with_deck(&app, |d| d.move_agent_now(&slot, crate::now()))
}

#[tauri::command]
pub async fn add_account(app: AppHandle) -> Res<String> {
    let id = with_deck(&app, Deck::add_account)?;
    crate::ui_windows::step_back(&app, crate::ui_windows::SETTINGS);
    Ok(id)
}

#[tauri::command]
pub async fn sign_in_account(app: AppHandle, id: String) -> Res<()> {
    with_deck(&app, |d| d.sign_in_account(&id))?;
    crate::ui_windows::step_back(&app, crate::ui_windows::SETTINGS);
    Ok(())
}

#[tauri::command]
pub async fn rename_account(app: AppHandle, id: String, label: String) -> Res<()> {
    with_deck(&app, |d| d.rename_account(&id, &label))
}

#[tauri::command]
pub async fn remove_account(app: AppHandle, id: String) -> Res<()> {
    with_deck(&app, |d| d.remove_account(&id))
}
