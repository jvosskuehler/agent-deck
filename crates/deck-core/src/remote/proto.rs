//! Was über die ständige Verbindung läuft: je Zeile ein JSON-Objekt. `deck-server feed`
//! schreibt [`ToDeck`], das Deck schreibt [`ToServer`].

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::accounts::{AccountLogin, ServerAccount};

/// Steigt, wenn sich eine Nachricht unverträglich ändert.
pub const VERSION: u32 = 1;
/// So oft meldet sich der Server ohne Anlass; bleibt das aus, gilt die Verbindung als tot.
pub const PING_S: u64 = 20;
pub const SILENT_S: u64 = 70;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Live {
    pub name: String,
    pub session_id: String,
    /// Unter welchem Konto des Laptops sie läuft; `None` = keines davon.
    #[serde(default)]
    pub account: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum ToDeck {
    Hello { v: u32, now: f64 },
    /// Eine Zustandsdatei der Sitzung `name`; `file` ohne Slot (`json`, `live.json` …).
    File { name: String, file: String, stamp: String, text: String },
    Gone { name: String, file: String },
    /// Neue ganze Zeilen eines Transcripts ab `off`; `off` 0 = von vorn.
    Log { path: String, off: u64, text: String },
    Live { sessions: Vec<Live> },
    /// Inhalt von `HEAD` des git-Ordners von `dir`; leer = kein Repo (mehr).
    Head { dir: String, head: String },
    /// Unterordner des Repos-Ordners mit `.git`.
    Repos { root: String, dirs: Vec<String> },
    Killed { name: String },
    /// Anmeldestand aller Konten aus [`ToServer::Accounts`].
    Logins { accounts: Vec<AccountLogin> },
    /// Verbrauch eines Kontos, wie ihn eine Statuszeile dort schrieb (`usage-live`).
    Usage { account: String, text: String },
    /// Ein Fehler auf dem Server fürs Protokoll des Decks.
    Note { text: String },
    Ping,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum ToServer {
    /// Erste Zeile: was das Deck schon hat. `files`: `<name>/<file>` → `stamp`.
    Start { deck: String, repos_root: String, files: BTreeMap<String, String>, logs: BTreeMap<String, u64> },
    Kill { name: String },
    /// Die Zustandsdateien dieser Sitzung noch einmal schicken.
    Resend { name: String },
    /// Die Konten des Laptops: nach jedem Verbinden und wenn sich etwas daran ändert.
    Accounts { accounts: Vec<ServerAccount> },
    /// Die Anmeldungen jetzt neu prüfen.
    CheckLogin,
}

/// Zustandsdateien, die der Server schickt (hinter `<slot>.`).
pub const STATE_FILES: [&str; 5] = ["json", "live.json", "ticket", "worktree", "progress"];

pub fn encode<T: Serialize>(m: &T) -> String {
    let mut s = serde_json::to_string(m).unwrap_or_default();
    s.push('\n');
    s
}

/// Eine Zeile; Unbekanntes (neuere Gegenseite, Begrüßung einer Shell) ist `None`.
pub fn decode<T: for<'a> Deserialize<'a>>(line: &str) -> Option<T> {
    serde_json::from_str(line.trim()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_survives_the_trip_and_noise_is_skipped() {
        let m = ToDeck::Log { path: "/h/a.jsonl".into(), off: 7, text: "{\"a\":\"ü\"}\n".into() };
        let line = encode(&m);
        assert_eq!(line.matches('\n').count(), 1, "eine Nachricht, eine Zeile");
        assert_eq!(decode::<ToDeck>(&line), Some(m));
        assert_eq!(decode::<ToDeck>("Welcome to Ubuntu"), None);
        assert_eq!(decode::<ToServer>(r#"{"t":"kill","name":"n"}"#), Some(ToServer::Kill { name: "n".into() }));
    }
}
