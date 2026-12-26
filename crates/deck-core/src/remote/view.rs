//! Der Abschnitt „Server“ im Einstellungsfenster.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::accounts::LoginState;
use super::probe::RemoteCheck;

/// Stand der ständigen Verbindung.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum RemoteLink {
    /// Wird gerade nicht gebraucht.
    #[default]
    Off,
    Connecting,
    Up,
    Unreachable,
    /// Der Server lässt nicht hinein.
    Denied,
    Broken,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RemoteAccount {
    pub id: String,
    pub label: String,
    /// `null` = der Server hat es noch nicht gemeldet.
    pub state: Option<LoginState>,
    /// Bis wann die Anmeldung gilt (Unix-Sekunden).
    pub until: Option<f64>,
}

/// Worum es in einem Hinweis zum Abgleich geht.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum SyncNoteKind {
    /// Der Abgleich scheiterte; `what` = Code und Grund.
    Failed,
    /// Ein Hook, der nur unter Windows läuft.
    HookLeft,
    PluginFailed,
    RepoFailed,
    /// Der Port ist auf dem Laptop schon vergeben.
    PortBusy,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SyncNote {
    pub kind: SyncNoteKind,
    pub what: String,
}

/// Der Abgleich mit dem Server (`remote::sync`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SyncView {
    pub on: bool,
    pub running: bool,
    /// Wann er zuletzt gelang (Unix-Sekunden).
    pub last: Option<f64>,
    pub notes: Vec<SyncNote>,
    /// Ports des Servers, die gerade auf dem Laptop offen sind.
    pub ports: Vec<u16>,
    /// Branches mit Arbeit, die vom Server kam (`server/…`).
    pub branches: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RemoteView {
    /// Eingerichteter oder zuletzt geprüfter Server, wie eingegeben.
    pub host: String,
    /// Eingerichtet: erst dann gibt es den Schalter.
    pub configured: bool,
    /// Remote-Modus: neue Agenten starten auf dem Server.
    pub mode: bool,
    pub link: RemoteLink,
    /// Ergebnis der letzten Prüfung; leer vor der ersten.
    pub checks: Vec<RemoteCheck>,
    /// Repos-Ordner auf dem Server.
    pub repos_root: String,
    /// Die Konten des Laptops und ihr Stand auf dem Server.
    pub accounts: Vec<RemoteAccount>,
    /// Agenten, die gerade auf dem Server laufen.
    pub sessions: u32,
    pub sync: SyncView,
}
