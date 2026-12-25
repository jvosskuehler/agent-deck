//! Welche Taste das Diktat startet und stoppt: jede außer Esc, allein oder mit Strg, Alt,
//! Windows. Gespeichert wird die Kennung (`deck_settings.json`, [`SETTING`]).

use crate::i18n::Lang;
use crate::shortcuts::ShortcutRow;
use serde_json::{Map, Value};

use super::trigger::VK_RCONTROL;

pub const SETTING: &str = "dictation_key";

/// Zusatztasten als Bits, dieselben Werte wie `MOD_*` von Windows. Umschalt fehlt: damit
/// wählt man beim Diktieren das Glätten.
pub const MOD_ALT: u32 = 1;
pub const MOD_CTRL: u32 = 2;
pub const MOD_WIN: u32 = 8;

pub const VK_LCONTROL: u32 = 0xA2;
pub const VK_LMENU: u32 = 0xA4;
/// AltGr; Windows schickt davor ein künstliches Strg links.
pub const VK_RMENU: u32 = 0xA5;
const VK_LWIN: u32 = 0x5B;
const VK_RWIN: u32 = 0x5C;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TalkKey {
    pub vk: u32,
    /// `MOD_*`; bei einer Zusatztaste allein immer 0.
    pub mods: u32,
    /// Kennung in den Einstellungen („right_ctrl“, „f9“, „ctrl+space“, „vk186“).
    pub id: String,
    de: String,
    en: String,
}

const MODS: [(u32, &str, &str, &str); 3] = [(MOD_CTRL, "ctrl", "Strg", "Ctrl"), (MOD_ALT, "alt", "Alt", "Alt"), (MOD_WIN, "win", "Win", "Win")];

const NAMED: [(u32, &str, &str, &str); 34] = [
    (VK_RCONTROL, "right_ctrl", "Strg rechts", "Right Ctrl"),
    (VK_LCONTROL, "left_ctrl", "Strg links", "Left Ctrl"),
    (VK_RMENU, "right_alt", "AltGr", "Right Alt"),
    (VK_LMENU, "left_alt", "Alt links", "Left Alt"),
    (0xA0, "left_shift", "Umschalt links", "Left Shift"),
    (0xA1, "right_shift", "Umschalt rechts", "Right Shift"),
    (VK_LWIN, "left_win", "Windows links", "Left Windows"),
    (VK_RWIN, "right_win", "Windows rechts", "Right Windows"),
    (0x14, "caps_lock", "Feststelltaste", "Caps Lock"),
    (0x90, "num_lock", "Num-Taste", "Num Lock"),
    (0x13, "pause", "Pause", "Pause"),
    (0x91, "scroll_lock", "Rollen", "Scroll Lock"),
    (0x2C, "print", "Druck", "Print Screen"),
    (0x5D, "menu", "Menütaste", "Menu key"),
    (0x20, "space", "Leertaste", "Space"),
    (0x0D, "enter", "Enter", "Enter"),
    (0x09, "tab", "Tab", "Tab"),
    (0x08, "backspace", "Rücktaste", "Backspace"),
    (0x2D, "insert", "Einfg", "Insert"),
    (0x2E, "delete", "Entf", "Delete"),
    (0x24, "home", "Pos1", "Home"),
    (0x23, "end", "Ende", "End"),
    (0x21, "page_up", "Bild auf", "Page Up"),
    (0x22, "page_down", "Bild ab", "Page Down"),
    (0x25, "left", "Pfeil links", "Left"),
    (0x26, "up", "Pfeil hoch", "Up"),
    (0x27, "right", "Pfeil rechts", "Right"),
    (0x28, "down", "Pfeil runter", "Down"),
    (0x6A, "num_multiply", "Num *", "Num *"),
    (0x6B, "num_plus", "Num +", "Num +"),
    (0x6D, "num_minus", "Num -", "Num -"),
    (0x6E, "num_decimal", "Num ,", "Num ."),
    (0x6F, "num_divide", "Num /", "Num /"),
    (0xE2, "less", "<", "<"),
];

/// Was auf der Taste steht, hängt an der Tastatur; die Kennung bleibt darum „vk186“.
const PRINTED: [(u32, &str, &str); 11] = [
    (0xBA, "Ü", ";"),
    (0xC0, "Ö", "`"),
    (0xDE, "Ä", "'"),
    (0xDB, "ß", "["),
    (0xDD, "´", "]"),
    (0xDC, "^", "\\"),
    (0xBF, "#", "/"),
    (0xBB, "+", "="),
    (0xBD, "-", "-"),
    (0xBC, ",", ","),
    (0xBE, ".", "."),
];

/// Kennung, deutscher und englischer Name einer Taste allein.
fn names(vk: u32) -> [String; 3] {
    let same = |id: String, label: String| [id, label.clone(), label];
    if let Some((_, id, de, en)) = NAMED.iter().find(|k| k.0 == vk) {
        return [(*id).into(), (*de).into(), (*en).into()];
    }
    match vk {
        0x30..=0x39 | 0x41..=0x5A => {
            let c = char::from(vk as u8);
            same(c.to_ascii_lowercase().into(), c.into())
        }
        0x60..=0x69 => same(format!("num{}", vk - 0x60), format!("Num {}", vk - 0x60)),
        0x70..=0x87 => same(format!("f{}", vk - 0x6F), format!("F{}", vk - 0x6F)),
        _ => {
            let (de, en) = PRINTED.iter().find(|k| k.0 == vk).map_or_else(|| (format!("Taste {vk}"), format!("Key {vk}")), |k| (k.1.into(), k.2.into()));
            [format!("vk{vk}"), de, en]
        }
    }
}

/// Das Bit einer Zusatztaste, für Umschalt 0; `None` = eine gewöhnliche Taste.
pub fn modifier(vk: u32) -> Option<u32> {
    match vk {
        VK_LCONTROL | VK_RCONTROL => Some(MOD_CTRL),
        VK_LMENU | VK_RMENU => Some(MOD_ALT),
        VK_LWIN | VK_RWIN => Some(MOD_WIN),
        0xA0 | 0xA1 => Some(0),
        _ => None,
    }
}

impl TalkKey {
    pub fn new(vk: u32, mods: u32) -> TalkKey {
        let mods = if modifier(vk).is_some() { 0 } else { mods };
        let [mut id, mut de, mut en] = names(vk);
        for (_, i, d, e) in MODS.iter().rev().filter(|m| mods & m.0 != 0) {
            id = format!("{i}+{id}");
            de = format!("{d}+{de}");
            en = format!("{e}+{en}");
        }
        TalkKey { vk, mods, id, de, en }
    }

    fn from_id(id: &str) -> Option<TalkKey> {
        let id = id.trim().to_lowercase();
        let mut parts: Vec<&str> = id.split('+').collect();
        let key = parts.pop()?;
        let mut mods = 0;
        for p in parts {
            mods |= MODS.iter().find(|m| m.1 == p)?.0;
        }
        (1..=254).find(|vk| names(*vk)[0] == key).map(|vk| TalkKey::new(vk, mods))
    }

    /// Die eingestellte Taste; fehlt sie oder ist sie unbekannt, Strg rechts.
    pub fn from_settings(settings: &Map<String, Value>) -> TalkKey {
        settings.get(SETTING).and_then(Value::as_str).and_then(TalkKey::from_id).unwrap_or_else(|| TalkKey::new(VK_RCONTROL, 0))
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

    /// Zusatztasten braucht jedes Programm für seine Tastenkürzel, alle anderen nimmt das
    /// Deck im Terminal für sich (ein Buchstabe stünde sonst mit im Eingabefeld).
    pub fn passes_through(&self) -> bool {
        modifier(self.vk).is_some()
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
        for bad in [json!(""), json!("quark"), json!("shift+a"), json!("ctrl+"), json!(5)] {
            assert_eq!(set(bad.clone()).vk, VK_RCONTROL, "{bad}");
        }
    }

    #[test]
    fn every_key_is_found_again_under_its_id_alone_and_with_others() {
        for vk in 1..=254 {
            for mods in [0, MOD_CTRL, MOD_CTRL | MOD_ALT | MOD_WIN] {
                let k = TalkKey::new(vk, mods);
                assert_eq!(set(json!(k.id)), k);
            }
        }
        assert_eq!(set(json!("F9")).label(Lang::German), "F9");
    }

    #[test]
    fn keys_carry_the_name_printed_on_them() {
        let german = |vk, mods| TalkKey::new(vk, mods).label(Lang::German).to_string();
        assert_eq!(german(0x41, 0), "A");
        assert_eq!(german(0x20, MOD_CTRL | MOD_ALT), "Strg+Alt+Leertaste");
        assert_eq!(german(0xBA, 0), "Ü");
        assert_eq!(german(VK_RMENU, MOD_CTRL), "AltGr", "das künstliche Strg gehört nicht dazu");
        assert_eq!(german(0xAD, 0), "Taste 173");
    }
}
