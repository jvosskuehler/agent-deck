//! Was über die ständige Verbindung läuft: je Zeile ein JSON-Objekt. `deck-server feed`
//! schreibt [`ToDeck`], das Deck schreibt [`ToServer`].

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::accounts::{AccountLogin, ServerAccount};
use super::sync::ask::{Ask, Port};
use crate::chats::exchange::Mail;
use crate::worker::record::{Owner, Phase};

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

/// Ein Arbeiter auf dem Server, soweit ihn eine Kachel braucht.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ServerWorker {
    pub name: String,
    pub phase: Phase,
    #[serde(default)]
    pub owner: Owner,
}

/// Der Titel des Decks für das Gespräch einer Sitzung.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionTitle {
    pub session_id: String,
    pub title: String,
}

/// Neues aus einem Transcript für die Kostenrechnung (`crate::costs::slim`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CostPiece {
    /// Unter `~/.claude/projects`, mit `/`.
    pub path: String,
    /// Bis zu diesem Byte ist das Transcript damit ausgewertet.
    pub to: u64,
    /// Ganze Zeilen; leer = bis dahin stand nichts für die Kosten darin.
    pub lines: String,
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
    /// Verbrauch eines Kontos, wie ihn eine Statuszeile oder ein Arbeiter dort schrieb (`usage-live`).
    Usage { account: String, text: String },
    /// Alle Arbeiter dieses Decks, die noch nicht zu Ende sind.
    Workers { all: Vec<ServerWorker> },
    /// Ändert sich, wenn dort Erinnerungen dazukommen oder sich ändern.
    Memories { stamp: String },
    /// Ein Chat dort will etwas vom Laptop.
    Ask { ask: Ask },
    /// Repo unter dem Repos-Ordner → Stand der Arbeit, die nur der Server hat.
    Out { repos: BTreeMap<String, String> },
    /// Ports, auf denen die Chats dort etwas anbieten.
    Ports { all: Vec<Port> },
    /// Verbrauch aus allen Transcripts dort, auch von Arbeitern und Chats ohne dieses Deck.
    Costs { pieces: Vec<CostPiece> },
    /// Nachrichten zwischen den Chats beider Seiten.
    Mail { mail: Mail },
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
    /// Wonach Arbeiter ihr Konto wählen, je Konto-Id: Cache des Pollers und Stand aus der
    /// letzten Antwort, dazu `worker_limits.json`. Zeiten nach der Uhr des Servers.
    Budget { usage: BTreeMap<String, Value>, live: BTreeMap<String, Value>, limits: Value },
    /// Ab jetzt [`ToDeck::Costs`] schicken; `seen` = Transcript → schon ausgewertete Bytes.
    Costs { seen: BTreeMap<String, u64> },
    /// Titel je Sitzung, für ihre Statuszeile.
    Titles { titles: BTreeMap<String, SessionTitle> },
    /// Kachel je Sitzung, für ihre Statuszeile: Inhalt von `refs.json` samt `slot`.
    Tiles { tiles: BTreeMap<String, Value> },
    /// Nachrichten zwischen den Chats beider Seiten.
    Mail { mail: Mail },
    /// Die Anmeldungen jetzt neu prüfen.
    CheckLogin,
    /// Ist der Abgleich an? Ohne ihn meldet der Server Erinnerungen, Arbeit und Ports nicht.
    Sync { on: bool },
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
