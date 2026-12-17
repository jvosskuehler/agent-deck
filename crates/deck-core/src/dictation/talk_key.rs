//! Welche Taste das Diktat startet und stoppt. Erlaubt ist nur, was beim Schreiben nichts
//! tippt; gespeichert wird die Kennung (`deck_settings.json`, [`SETTING`]).

use crate::i18n::Lang;
use crate::shortcuts::ShortcutRow;
use serde_json::{Map, Value};

use super::trigger::VK_RCONTROL;

pub const SETTING: &str = "dictation_key";

pub const VK_LCONTROL: u32 = 0xA2;
/// AltGr; Windows schickt davor ein künstliches Strg links.
pub const VK_RMENU: u32 = 0xA5;
const VK_F1: u32 = 0x70;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TalkKey {
    pub vk: u32,
    /// Kennung in den Einstellungen („right_ctrl“, „f9“).
    pub id: String,
    de: String,
    en: String,
}

const NAMED: [(u32, &str, &str, &str); 8] = [
    (VK_RCONTROL, "right_ctrl", "Strg rechts", "Right Ctrl"),
    (VK_LCONTROL, "left_ctrl", "Strg links", "Left Ctrl"),
    (VK_RMENU, "right_alt", "AltGr", "Right Alt"),
    (0x14, "caps_lock", "Feststelltaste", "Caps Lock"),
    (0x13, "pause", "Pause", "Pause"),
    (0x91, "scroll_lock", "Rollen", "Scroll Lock"),
    (0x2D, "insert", "Einfg", "Insert"),
    (0x5D, "menu", "Menütaste", "Menu key"),
];

fn all() -> impl Iterator<Item = TalkKey> {
    let named = NAMED.iter().map(|(vk, id, de, en)| TalkKey { vk: *vk, id: (*id).into(), de: (*de).into(), en: (*en).into() });
    let function = (1..=24).map(|n| TalkKey { vk: VK_F1 + n - 1, id: format!("f{n}"), de: format!("F{n}"), en: format!("F{n}") });
    named.chain(function)
}

impl TalkKey {
    /// `None` = mit der Taste wird geschrieben oder bedient.
    pub fn from_vk(vk: u32) -> Option<TalkKey> {
        all().find(|k| k.vk == vk)
    }

    /// Die eingestellte Taste; fehlt sie oder ist sie unbekannt, Strg rechts.
    pub fn from_settings(settings: &Map<String, Value>) -> TalkKey {
        let id = settings.get(SETTING).and_then(Value::as_str).unwrap_or_default().trim().to_lowercase();
        all().find(|k| k.id == id).or_else(|| TalkKey::from_vk(VK_RCONTROL)).expect("Strg rechts steht in der Liste")
    }

    pub fn label(&self, lang: Lang) -> &str {
        match lang {
            Lang::German => &self.de,
            Lang::English => &self.en,
        }
    }

    /// Ihre Zeilen im Fenster „Tastenkürzel“.
    pub fn shortcuts(&self, lang: Lang) -> [ShortcutRow; 2] {
        let key = self.label(lang);
        [
            ShortcutRow { keys: key.into(), action: lang.l("Diktat in den Agenten starten, nochmal: einfügen (Esc verwirft)", "Start dictating into the agent, again: insert (Esc discards)").into() },
            ShortcutRow { keys: format!("Shift+{key}"), action: lang.l("Dasselbe, Claude glättet den Text", "The same, Claude tidies up the text").into() },
        ]
    }

    /// Strg und AltGr braucht jedes Programm für seine Tastenkürzel, alle anderen nimmt das
    /// Deck im Terminal für sich (die Feststelltaste schaltete sonst mit um).
    pub fn passes_through(&self) -> bool {
        matches!(self.vk, VK_RCONTROL | VK_LCONTROL | VK_RMENU)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn set(v: Value) -> TalkKey {
        TalkKey::from_settings(json!({ SETTING: v }).as_object().unwrap())
    }

    #[test]
    fn without_a_usable_setting_it_is_right_ctrl() {
        assert_eq!(TalkKey::from_settings(&Map::new()).vk, VK_RCONTROL);
        assert_eq!(set(json!("a")).vk, VK_RCONTROL);
        assert_eq!(set(json!(5)).vk, VK_RCONTROL);
    }

    #[test]
    fn every_key_is_found_again_under_its_id_and_ids_are_unique() {
        let keys: Vec<TalkKey> = all().collect();
        for k in &keys {
            assert_eq!(&set(json!(k.id)), k);
            assert_eq!(keys.iter().filter(|o| o.id == k.id || o.vk == k.vk).count(), 1, "{}", k.id);
        }
        assert_eq!(set(json!("F9")).label(Lang::German), "F9");
    }

    #[test]
    fn keys_one_writes_with_are_refused() {
        // A, Leertaste, Enter, Rücktaste, Umschalt links, Esc, Windows
        for vk in [0x41, 0x20, 0x0D, 0x08, 0xA0, 0x1B, 0x5B] {
            assert_eq!(TalkKey::from_vk(vk), None, "{vk:#x}");
        }
    }
}
