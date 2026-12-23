//! Zuletzt geschlossene Chats, wie „Geschlossenen Tab wieder öffnen“ im Browser: jeder
//! Chat mit Gespräch, den der Nutzer über die Kachel oder das Fensterkreuz schließt, kommt
//! oben auf einen Stapel (`closed_chats.json`), die Taste `config::REOPEN_CLOSED_HOTKEY`
//! nimmt den obersten herunter und setzt ihn per `--resume` fort.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::agent_flags::valid_session;
use crate::restore::Chat;

/// Datei im App-Ordner.
pub const FILE: &str = "closed_chats.json";
pub const VERSION: u32 = 1;
/// So viele merkt sich der Stapel; der älteste fällt heraus.
pub const KEEP: usize = 20;

/// Der Stapel, der zuletzt geschlossene am Ende.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ClosedChats {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub chats: Vec<Chat>,
}

impl ClosedChats {
    /// Tolerant: fehlt, kaputt oder fremde Version = leer; ein unlesbarer Eintrag fällt allein heraus.
    pub fn load(v: Option<Value>) -> ClosedChats {
        let Some(Value::Object(m)) = v else { return ClosedChats::default() };
        if m.get("version").and_then(Value::as_u64) != Some(u64::from(VERSION)) {
            return ClosedChats::default();
        }
        let chats = match m.get("chats") {
            Some(Value::Array(a)) => a.iter().filter_map(|c| serde_json::from_value::<Chat>(c.clone()).ok()).filter(|c| valid_session(&c.session_id)).collect(),
            _ => Vec::new(),
        };
        ClosedChats { version: VERSION, chats }
    }

    pub fn to_value(&self) -> Value {
        serde_json::to_value(ClosedChats { version: VERSION, chats: self.chats.clone() }).unwrap_or(Value::Null)
    }

    /// Ein geschlossener Chat kommt oben drauf. Ohne Gespräch gibt es nichts fortzusetzen;
    /// dieselbe Session steht nur einmal im Stapel. Liefert, ob er sich geändert hat.
    pub fn remember(&mut self, chat: &Chat, now: f64) -> bool {
        let sid = chat.session_id.trim();
        if !valid_session(sid) {
            return false;
        }
        self.chats.retain(|c| c.session_id != sid);
        self.chats.push(Chat {
            session_id: sid.to_string(),
            side: None,
            shell: None,
            closed_at: Some(now),
            restoring: false,
            kept: false,
            ..chat.clone()
        });
        let excess = self.chats.len().saturating_sub(KEEP);
        self.chats.drain(..excess);
        true
    }

    /// Den zuletzt geschlossenen herunternehmen. Wer inzwischen wieder offen ist
    /// (`is_open` mit seiner Session), fällt dabei heraus. Wer gerade nicht aufgehen kann
    /// (`can_open`, etwa ohne seine Distro), bleibt liegen und hält die älteren nicht auf.
    pub fn take_latest(&mut self, is_open: impl Fn(&str) -> bool, can_open: impl Fn(&Chat) -> bool) -> Option<Chat> {
        for i in (0..self.chats.len()).rev() {
            if is_open(&self.chats[i].session_id) {
                self.chats.remove(i);
            } else if can_open(&self.chats[i]) {
                return Some(self.chats.remove(i));
            }
        }
        None
    }
}

#[cfg(test)]
#[path = "closed_chats_tests.rs"]
mod tests;
