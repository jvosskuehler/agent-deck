//! Die Sprechtaste fürs Diktieren: die eingestellte anwenden und im Einstellungsfenster
//! eine neue wählen. Gewählt wird am Tastatur-Hook, nicht in der Oberfläche: die sieht
//! AltGr als Strg und manche Taste gar nicht.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use deck_core::dictation::talk_key::{self, TalkKey};
use deck_core::dictation::trigger::{VK_ESCAPE, VK_RCONTROL};
use deck_win::key_watch::{self, Key};
use serde_json::{Map, Value};
use tauri::AppHandle;

use crate::applog::note;
use crate::state::{lock, shared};

const CHOOSE_FOR: Duration = Duration::from_secs(10);

static CURRENT: AtomicU32 = AtomicU32::new(VK_RCONTROL);
static CHOICE: Mutex<Option<Choice>> = Mutex::new(None);

/// Eine laufende Wahl: die zuletzt gedrückte Taste gilt, sobald sie losgelassen wird.
struct Choice {
    out: Sender<u32>,
    pressed: Option<u32>,
}

pub fn current() -> u32 {
    CURRENT.load(Ordering::Relaxed)
}

/// Beim Verbinden, beim Trennen (`active` = false) und nach jeder Wahl.
pub fn apply(settings: &Map<String, Value>, active: bool) {
    let key = TalkKey::from_settings(settings);
    CURRENT.store(key.vk, Ordering::Relaxed);
    key_watch::take_key((active && !key.passes_through()).then_some(key.vk));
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
        c.pressed = Some(key.vk);
    } else if c.pressed == Some(key.vk) {
        let _ = c.out.send(key.vk);
        *choice = None;
        key_watch::set_choosing(false);
    }
    true
}

/// Belegt ein Kürzel des Decks (`jump_hotkey`, `front_hotkeys` …) die Taste schon allein?
fn used_by_deck(settings: &Map<String, Value>, key: &TalkKey) -> bool {
    let same = |v: &Value| v.as_str().is_some_and(|c| c.trim().eq_ignore_ascii_case(&key.id));
    settings
        .iter()
        .filter(|(name, _)| name.ends_with("_hotkey") || name.ends_with("_hotkeys"))
        .any(|(_, v)| same(v) || v.as_array().is_some_and(|list| list.iter().any(same)))
}

/// Knopf „Ändern“: wartet auf einen Tastendruck und speichert ihn. Antwort: der Name der
/// neuen Taste, `None` = abgebrochen (Esc, zu lange nichts, anderes Fenster).
#[tauri::command]
pub async fn orpheus_pick_key(app: AppHandle) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let (out, picked) = channel();
        set_choice(Some(Choice { out, pressed: None }));
        let vk = picked.recv_timeout(CHOOSE_FOR);
        set_choice(None);
        let Ok(vk) = vk else { return Ok(None) };
        if vk == VK_ESCAPE {
            return Ok(None);
        }
        let s = shared(&app);
        let mut deck = lock(&s.deck);
        let lang = deck.lang;
        let Some(key) = TalkKey::from_vk(vk) else {
            return Err(lang.l("Diese Taste brauchst du zum Schreiben, nimm z. B. F9 oder Strg rechts", "You need this key for typing, try F9 or right Ctrl").to_string());
        };
        if used_by_deck(&deck.store.settings, &key) {
            return Err(lang.l("Diese Taste benutzt das Deck schon", "The deck already uses this key").to_string());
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
        let key = |vk, down| Key { vk, down };
        assert!(!choose(key(ALT_GR, true)), "ohne Wahl gehört die Taste dem Diktat");
        let (out, picked) = channel();
        set_choice(Some(Choice { out, pressed: None }));
        assert!(choose(key(0x0D, false)), "das Enter, das den Knopf drückte");
        for k in [key(LCTRL, true), key(ALT_GR, true), key(LCTRL, false)] {
            assert!(choose(k));
        }
        assert!(picked.try_recv().is_err());
        assert!(choose(key(ALT_GR, false)));
        assert_eq!(picked.try_recv(), Ok(ALT_GR));
        assert!(!choose(key(ALT_GR, true)));
    }

    #[test]
    fn a_key_the_deck_uses_alone_is_taken() {
        let f20 = TalkKey::from_vk(0x83).unwrap();
        let used = |settings: Value| used_by_deck(settings.as_object().unwrap(), &f20);
        assert!(used(json!({"jump_hotkey": "F20"})));
        assert!(used(json!({"front_hotkeys": ["ctrl+f19", "f20"]})));
        assert!(!used(json!({"jump_hotkey": "ctrl+f20", "dictation_key": "f20"})));
    }
}
