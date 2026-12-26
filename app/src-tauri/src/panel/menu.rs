//! Die nativen Menüs des Panels (`deck/ui/connect.py`):
//! - Kachel (`_card_menu`): Model, Ticket, Effort, Mode als Untermenüs, darunter
//!   „Agent schließen“. Ein bewusst per Rechtsklick gewählter Eintrag ist Absicht genug,
//!   darum ohne Rückfrage.
//! - Kopf eines Blocks per Rechtsklick (`_forget_menu`): Block vergessen.
//! - ＋-Karte per Rechtsklick: `plus_menu.rs`.
//!
//! Die Einträge tragen ihre Wirkung in der ID (`model|B3|opus[1m]`); `handle` führt sie
//! aus, wenn Tauri das Menü-Ereignis meldet.

use std::sync::atomic::Ordering;

use deck_core::claude::settings::{EFFORT_CHOICES, MODEL_CHOICES};
use deck_core::i18n::Lang;
use deck_core::menu::{MenuAction, capitalize};
use tauri::menu::{CheckMenuItem, IsMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::{AppHandle, Wry};

use crate::state::{lock, shared};
use crate::to_server::Offer;
use crate::ui_windows::{PANEL, get};

pub(crate) fn item(app: &AppHandle, label: &str, action: MenuAction) -> tauri::Result<MenuItem<Wry>> {
    MenuItem::with_id(app, action.id(), label, true, None::<&str>)
}

/// Das Menü für `slot` bauen.
fn build(app: &AppHandle, slot: &str) -> tauri::Result<Menu<Wry>> {
    let s = shared(app);
    let (lang, current_ticket, cycle, account_rows, move_now, server) = {
        let mut d = lock(&s.deck);
        (d.lang, d.store.tickets.get(slot).cloned(), d.mode_cycle(), d.account_menu(slot), d.can_move_now(slot), d.server_offer(slot))
    };
    let models = Submenu::with_id(app, "m-model", "Model", true)?;
    for (label, value) in MODEL_CHOICES {
        models.append(&item(app, label, MenuAction::Model(slot.into(), value.into()))?)?;
    }
    let ticket = Submenu::with_id(app, "m-ticket", "Ticket", true)?;
    ticket.append(&item(app, lang.l("Ticket zuweisen …", "Assign ticket …"), MenuAction::AssignTicket(slot.into()))?)?;
    if let Some(t) = current_ticket {
        let label = if lang.is_english() { format!("Remove ticket “{t}”") } else { format!("Ticket „{t}“ entfernen") };
        ticket.append(&item(app, &label, MenuAction::ClearTicket(slot.into()))?)?;
    }
    let effort = Submenu::with_id(app, "m-effort", "Effort", true)?;
    for label in EFFORT_CHOICES {
        effort.append(&item(app, label, MenuAction::Effort(slot.into(), label.into()))?)?;
    }
    let mode = Submenu::with_id(app, "m-mode", "Mode", true)?;
    for m in &cycle {
        mode.append(&item(app, &capitalize(m), MenuAction::Mode(slot.into(), m.clone()))?)?;
    }
    // „Konto“ nur mit mehr als einem Konto: festlegen oder dem Standard folgen, mit Haken
    // an der jetzigen Wahl.
    let account = Submenu::with_id(app, "m-account", lang.l("Konto", "Account"), true)?;
    for (label, id, checked) in &account_rows {
        let action = MenuAction::Account(slot.into(), id.clone());
        account.append(&CheckMenuItem::with_id(app, action.id(), label, true, *checked, None::<&str>)?)?;
    }
    // Der Umzug wartet auf das Ende der Antwort: von Hand geht er sofort.
    if move_now {
        account.append(&PredefinedMenuItem::separator(app)?)?;
        account.append(&item(app, deck_core::account_wait::now_label(lang), MenuAction::AccountNow(slot.into()))?)?;
    }
    let to_server = Submenu::with_id(app, "m-server", lang.l("Auf den Server umziehen", "Move to the server"), server == Offer::Move)?;
    to_server.append(&item(app, lang.l("Sanft: lässt Arbeiter bis zu 30 Minuten fertig werden (spart Tokens)", "Gently: gives workers up to 30 minutes to finish (saves tokens)"), MenuAction::ToServer(slot.into(), false))?)?;
    to_server.append(&item(app, lang.l("Sofort: bricht die laufende Antwort ab, Arbeiter kommen mit", "Now: cuts off the running reply, workers come along"), MenuAction::ToServer(slot.into(), true))?)?;
    let stay = item(app, lang.l("Umzug auf den Server abbrechen", "Cancel the move to the server"), MenuAction::StayHere(slot.into()))?;
    let close = if lang.is_english() { format!("Close agent {slot}") } else { format!("Agent {slot} schließen") };
    let (separator, close) = (PredefinedMenuItem::separator(app)?, item(app, &close, MenuAction::Close(slot.into()))?);
    let mut items: Vec<&dyn IsMenuItem<Wry>> = vec![&models, &ticket, &effort, &mode];
    if !account_rows.is_empty() {
        items.push(&account);
    }
    match server {
        Offer::None => {}
        Offer::Cancel => items.push(&stay),
        Offer::Empty | Offer::Move => items.push(&to_server),
    }
    items.extend([&separator as &dyn IsMenuItem<Wry>, &close]);
    Menu::with_items(app, &items)
}

/// Name des Blocks für die Menütexte: das Repo, sonst „Fenster A“.
fn block_name(app: &AppHandle, win: &str) -> (String, Lang, bool) {
    let s = shared(app);
    let d = lock(&s.deck);
    let name = d.store.bindings.get(win).cloned().unwrap_or_else(|| format!("{} {win}", d.lang.l("Fenster", "Window")));
    (name, d.lang, d.home_win.as_deref() == Some(win))
}

/// Rechtsklick auf den Kopf eines Blocks. `None` für den Heimat-Block: er entsteht beim
/// Start neu, Vergessen wäre also wirkungslos.
fn build_block(app: &AppHandle, win: &str) -> tauri::Result<Option<Menu<Wry>>> {
    let (name, lang, home) = block_name(app, win);
    if home {
        return Ok(None);
    }
    let label = if lang.is_english() { format!("Forget “{name}”") } else { format!("„{name}“ vergessen") };
    Menu::with_items(app, &[&item(app, &label, MenuAction::Forget(win.into()))?]).map(Some)
}

/// Ein Menü an der Zeigerposition zeigen. Blockiert, bis es zu ist; solange bleibt
/// das Panel offen (es klappte sonst unter dem Menü weg).
pub(crate) fn popup(app: &AppHandle, what: &str, menu: tauri::Result<Option<Menu<Wry>>>) {
    let s = shared(app);
    crate::tooltip::hide(app);
    let Some(panel) = get(app, PANEL) else { return };
    match menu {
        Ok(Some(menu)) => {
            s.menu_open.store(true, Ordering::SeqCst);
            let _ = panel.popup_menu(&menu);
            s.menu_open.store(false, Ordering::SeqCst);
        }
        Ok(None) => {}
        Err(e) => crate::applog::note(format!("Kontextmenü {what}: {e}")),
    }
}

/// Kontextmenü einer Kachel.
pub fn show(app: &AppHandle, slot: &str) {
    popup(app, slot, build(app, slot).map(Some));
}

/// Kontextmenü des Kopfes eines Blocks.
pub fn show_block(app: &AppHandle, win: &str) {
    popup(app, win, build_block(app, win));
}

/// Ein Eintrag wurde gewählt.
pub fn handle(app: &AppHandle, id: &str) {
    let Some(action) = MenuAction::parse(id) else { return };
    let s = shared(app);
    match &action {
        MenuAction::AssignTicket(slot) => return crate::ticket_dialog::open(app, slot),
        MenuAction::OtherFolder(env) => return crate::plus_menu::pick_and_start(app, *env),
        _ => {}
    }
    let now = crate::now();
    let mut d = lock(&s.deck);
    match action {
        MenuAction::Model(slot, v) => d.set_slot_model(&slot, &v),
        MenuAction::ClearTicket(slot) => d.clear_ticket(&slot),
        MenuAction::Effort(slot, v) => d.set_slot_effort(&slot, &v),
        MenuAction::Mode(slot, v) => d.menu_set_mode(&slot, &v),
        MenuAction::Close(slot) => d.close_agent(&slot),
        MenuAction::Account(slot, id) => {
            if let Err(why) = d.set_agent_account(&slot, id.as_deref()) {
                crate::applog::note(format!("Kontextmenü Konto {slot}: {why}"));
            }
        }
        MenuAction::AccountNow(slot) => {
            if let Err(why) = d.move_agent_now(&slot, crate::now()) {
                crate::applog::note(format!("Kontextmenü Konto {slot}: {why}"));
            }
        }
        MenuAction::ToServer(slot, at_once) => d.move_to_server(&slot, at_once, now),
        MenuAction::StayHere(slot) => d.stay_on_laptop(&slot),
        MenuAction::Forget(win) => d.forget_window(&win),
        MenuAction::NewIn(env, folder) => d.start_in(env, &folder, now),
        MenuAction::Resume(env, sid, cwd) => d.resume_session(env, &sid, &cwd, now),
        MenuAction::StartAt(deck_core::restore::Env::Remote, win) => d.create_remote(&win, now),
        MenuAction::StartAt(_, win) => d.create_local(&win, now),
        MenuAction::Pin(folder) => d.pin_folder(&folder),
        MenuAction::Unpin(folder) => d.unpin_folder(&folder),
        MenuAction::AssignTicket(_) | MenuAction::OtherFolder(_) => {}
    }
    drop(d);
    crate::poll::nudge(app);
}
