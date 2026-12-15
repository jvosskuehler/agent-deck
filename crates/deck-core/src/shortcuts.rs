//! Die Tastenkürzel, wie das Fenster „Tastenkürzel“ sie auflistet: die globalen des Decks
//! und Alt+V aus Claude Code (Bild einfügen; Strg+V fügt in Windows Terminal nur Text ein).
//! Es sind dieselben Einstellungen, die `app/src-tauri/src/lib.rs` beim Start liest
//! (`jump_hotkey`, `front_hotkeys`, `new_agent_hotkey`, `reopen_closed_hotkey`, `fullscreen_hotkey`,
//! `costs_hotkey`); eine leere Einstellung schaltet ein Kürzel ab, es fehlt dann auch in
//! der Liste. Kürzel einer
//! Erweiterung hängt die App an (`extension.rs`).

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use ts_rs::TS;

use crate::config::{
    COSTS_HOTKEY, FRONT_HOTKEYS, FULLSCREEN_HOTKEY, JUMP_HOTKEY, NEW_AGENT_HOTKEY, REOPEN_CLOSED_HOTKEY, STANDBY_BACK_HOTKEY, STANDBY_LEFT_HOTKEY,
    STANDBY_RIGHT_HOTKEY,
};
use crate::i18n::Lang;

/// Eine Zeile der Liste.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ShortcutRow {
    /// Die Tasten zum Anzeigen, etwa „Strg+Shift+<“.
    pub keys: String,
    /// Was sie tut.
    pub action: String,
}

/// Eine einzelne Kombination aus den Einstellungen: fehlt sie, gilt `default`.
pub fn single(settings: &Map<String, Value>, key: &str, default: &str) -> String {
    match settings.get(key) {
        Some(Value::String(s)) => s.trim().to_string(),
        _ => default.to_string(),
    }
}

/// Alle wirksamen Kürzel in fester Reihenfolge.
pub fn rows(settings: &Map<String, Value>, lang: Lang) -> Vec<ShortcutRow> {
    let mut out = Vec::new();
    let mut add = |combo: &str, de: &str, en: &str| {
        if !combo.trim().is_empty() {
            out.push(ShortcutRow { keys: display(combo), action: lang.l(de, en).to_string() });
        }
    };
    add(&single(settings, "jump_hotkey", JUMP_HOTKEY), "Zum Agenten, der am längsten wartet", "Jump to the agent waiting longest");
    for c in crate::front::combos(settings.get("front_hotkeys"), &FRONT_HOTKEYS) {
        add(&c, "Alle Agenten nach vorn, nochmal: zurück", "All agents to the front, again: back");
    }
    add(&single(settings, "new_agent_hotkey", NEW_AGENT_HOTKEY), "Neuer Agent (im Block des zuletzt benutzten)", "New agent (in the block of the last one used)");
    add(&single(settings, "reopen_closed_hotkey", REOPEN_CLOSED_HOTKEY), "Zuletzt geschlossenen Chat wieder öffnen (im Agentenfenster)", "Reopen the chat closed last (in an agent window)");
    add(&single(settings, "fullscreen_hotkey", FULLSCREEN_HOTKEY), "Agent vorn auf Vollbild, nochmal: zurück", "Agent in front to full screen, again: back");
    add(&single(settings, "costs_hotkey", COSTS_HOTKEY), "Tokenkosten je Ticket zeigen, nochmal: weg", "Show token cost per ticket, again: hide it");
    if settings.get("standby_shelf").and_then(Value::as_bool).unwrap_or(false) {
        add(&single(settings, "standby_left_hotkey", STANDBY_LEFT_HOTKEY), "Agent vorn links weglegen (Langläufer)", "Park the agent in front on the left (long runner)");
        add(&single(settings, "standby_right_hotkey", STANDBY_RIGHT_HOTKEY), "Agent vorn rechts weglegen (Brachliegend)", "Park the agent in front on the right (on hold)");
        add(&single(settings, "standby_back_hotkey", STANDBY_BACK_HOTKEY), "Zuletzt Weggelegten zurückholen", "Bring back the agent parked last");
    }
    add("alt+v", "Bild aus der Zwischenablage einfügen", "Paste image from clipboard");
    out
}

/// `ctrl+shift+<` → `Strg+Shift+<`, `f20` → `F20`.
pub fn display(combo: &str) -> String {
    combo
        .split('+')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(|p| match p.to_lowercase().as_str() {
            "ctrl" | "strg" => "Strg".to_string(),
            "alt" => "Alt".to_string(),
            "shift" => "Shift".to_string(),
            "win" => "Win".to_string(),
            "space" | "leertaste" => "Leertaste".to_string(),
            "kleiner" => "<".to_string(),
            other => other.to_uppercase(),
        })
        .collect::<Vec<_>>()
        .join("+")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn without_settings_all_default_shortcuts_are_listed() {
        let r = rows(&Map::new(), Lang::German);
        let keys: Vec<&str> = r.iter().map(|x| x.keys.as_str()).collect();
        assert_eq!(keys, ["Strg+<", "Strg+Shift+<", "Strg+Alt+N", "Strg+Shift+T", "Strg+Alt+F", "Strg+Alt+D", "Alt+V"]);
    }

    #[test]
    fn an_empty_setting_switches_a_shortcut_off_and_a_changed_one_shows_up() {
        let s = json!({"jump_hotkey": "", "front_hotkeys": "ctrl+f19", "new_agent_hotkey": "", "reopen_closed_hotkey": "", "fullscreen_hotkey": "", "costs_hotkey": ""});
        let keys: Vec<String> = rows(s.as_object().unwrap(), Lang::German).into_iter().map(|x| x.keys).collect();
        assert_eq!(keys, ["Strg+F19", "Alt+V"]);
    }
}
