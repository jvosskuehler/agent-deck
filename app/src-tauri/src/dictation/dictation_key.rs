//! Die Sprechtaste fürs Diktieren: die eingestellte anwenden und im Einstellungsfenster
//! eine neue wählen. Gewählt wird am Tastatur-Hook, nicht in der Oberfläche: die sieht
//! AltGr als Strg und manche Taste gar nicht.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use deck_core::dictation::talk_key::{self, TalkKey, modifier};
use deck_core::dictation::trigger::{VK_ESCAPE, VK_RCONTROL};
use deck_core::i18n::Lang;
use deck_win::key_watch::{self, Key};
use serde_json::{Map, Value};
use tauri::AppHandle;

use crate::applog::note;
use crate::state::{lock, shared};

const CHOOSE_FOR: Duration = Duration::from_secs(10);

static CURRENT: AtomicU32 = AtomicU32::new(VK_RCONTROL);
static CURRENT_MODS: AtomicU32 = AtomicU32::new(0);
static CHOICE: Mutex<Option<Choice>> = Mutex::new(None);

/// Eine laufende Wahl: die zuletzt gedrückte Taste gilt, sobald sie losgelassen wird.
struct Choice {
    out: Sender<(u32, u32)>,
    pressed: Option<(u32, u32)>,
    /// Zusatztasten, die gerade unten sind. Windows weiß davon nichts, sie sind verschluckt.
    held: Vec<u32>,
}

/// Taste und Zusatztasten.
pub fn current() -> (u32, u32) {
    (CURRENT.load(Ordering::Relaxed), CURRENT_MODS.load(Ordering::Relaxed))
}

/// Beim Verbinden, beim Trennen (`active` = false) und nach jeder Wahl.
pub fn apply(settings: &Map<String, Value>, active: bool) {
    let key = TalkKey::from_settings(settings);
    CURRENT.store(key.vk, Ordering::Relaxed);
    CURRENT_MODS.store(key.mods, Ordering::Relaxed);
    key_watch::set_own_key(if active { key.vk } else { 0 }, key.mods, key.passes_through());
}

fn set_choice(choice: Option<Choice>) {
    key_watch::set_choosing(choice.is_some());
    *CHOICE.lock().unwrap_or_else(PoisonError::into_inner) = choice;
}

/// Läuft eine Wahl, gehört ihr die Taste (`true`).
pub fn choose(key: Key) -> bool {
    let mut choice = CHOICE.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(c) = choice.as_mut() else { return false };
    if key.down {
        let mods = if modifier(key.vk).is_some() { 0 } else { c.held.iter().filter_map(|vk| modifier(*vk)).fold(0, |a, b| a | b) };
        // Eine Wiederholung nach dem Loslassen der Zusatztaste ändert die Wahl nicht mehr.
        if c.pressed.is_none_or(|(vk, _)| vk != key.vk) {
            c.pressed = Some((key.vk, mods));
        }
        if modifier(key.vk).is_some() && !c.held.contains(&key.vk) {
            c.held.push(key.vk);
        }
    } else {
        c.held.retain(|vk| *vk != key.vk);
        if let Some(picked) = c.pressed.filter(|(vk, _)| *vk == key.vk) {
            let _ = c.out.send(picked);
            *choice = None;
            key_watch::set_choosing(false);
        }
    }
    true
}

/// Ist das schon ein Kürzel des Decks? Beide reagierten sonst auf denselben Druck.
fn used_by_deck(settings: &Map<String, Value>, key: &TalkKey) -> bool {
    deck_core::shortcuts::rows(settings, Lang::German)
        .iter()
        .filter_map(|row| deck_win::hotkey::parse(&row.keys))
        .any(|c| c.vk == key.vk && c.modifiers == key.mods)
}

/// Knopf „Ändern“: wartet auf einen Tastendruck und speichert ihn. Antwort: der Name der
/// neuen Taste, `None` = abgebrochen (Esc, anderes Fenster).
#[tauri::command]
pub async fn orpheus_pick_key(app: AppHandle) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let (out, picked) = channel();
        set_choice(Some(Choice { out, pressed: None, held: Vec::new() }));
        let choice = picked.recv_timeout(CHOOSE_FOR);
        set_choice(None);
        let s = shared(&app);
        let mut deck = lock(&s.deck);
        let lang = deck.lang;
        let key = match choice {
            Ok((VK_ESCAPE, _)) | Err(RecvTimeoutError::Disconnected) => return Ok(None),
            Ok((vk, mods)) => TalkKey::new(vk, mods),
            Err(RecvTimeoutError::Timeout) => {
                note("Diktieren: Wahl der Sprechtaste ohne Tastendruck beendet");
                return Err(lang.l("Keine Taste erkannt", "No key detected").to_string());
            }
        };
        if used_by_deck(&deck.store.settings, &key) {
            note(format!("Diktieren: {} abgelehnt, schon ein Kürzel des Decks", key.id));
            return Err(format!("{} {}", key.label(lang), lang.l("nutzt schon das Deck", "is used by the deck")));
        }
        deck.store.settings.insert(talk_key::SETTING.into(), key.id.clone().into());
        deck.store.save_settings();
        apply(&deck.store.settings, crate::dictation::wanted());
        note(format!("Diktieren: Sprechtaste jetzt {}", key.id));
        Ok(Some(key.label(lang).to_string()))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn orpheus_cancel_pick() {
    set_choice(None);
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn the_last_key_pressed_counts_once_it_is_released() {
        const LCTRL: u32 = 0xA2;
        const ALT_GR: u32 = 0xA5;
        let key = |vk, down| Key { vk, down, mods: 0 };
        assert!(!choose(key(ALT_GR, true)), "ohne Wahl gehört die Taste dem Diktat");
        let (out, picked) = channel();
        set_choice(Some(Choice { out, pressed: None, held: Vec::new() }));
        assert!(choose(key(0x0D, false)), "das Enter, das den Knopf drückte");
        for k in [key(LCTRL, true), key(ALT_GR, true), key(LCTRL, false)] {
            assert!(choose(k));
        }
        assert!(picked.try_recv().is_err());
        assert!(choose(key(ALT_GR, false)));
        assert_eq!(picked.try_recv(), Ok((ALT_GR, 0)));
        assert!(!choose(key(ALT_GR, true)));

        const SPACE: u32 = 0x20;
        let (out, picked) = channel();
        set_choice(Some(Choice { out, pressed: None, held: Vec::new() }));
        for k in [key(LCTRL, true), key(SPACE, true), key(LCTRL, false), key(SPACE, true), key(SPACE, false)] {
            assert!(choose(k));
        }
        assert_eq!(picked.try_recv(), Ok((SPACE, talk_key::MOD_CTRL)), "Kombination, Strg zuerst losgelassen");
    }

    #[test]
    fn shortcuts_of_the_deck_are_refused_even_the_ones_not_in_the_settings() {
        let used = |vk, mods, settings: Value| used_by_deck(settings.as_object().unwrap(), &TalkKey::new(vk, mods));
        let ctrl_alt = talk_key::MOD_CTRL | talk_key::MOD_ALT;
        assert!(used(0x83, 0, json!({"front_hotkeys": ["ctrl+f19", "f20"]})));
        assert!(!used(0x83, 0, json!({"jump_hotkey": "ctrl+f20", "dictation_key": "f20"})));
        assert!(used(0x4E, ctrl_alt, json!({})), "Strg+Alt+N");
        assert!(!used(0x4E, 0, json!({})));
        assert!(!used(0x4E, ctrl_alt, json!({"new_agent_hotkey": ""})));
    }
}
