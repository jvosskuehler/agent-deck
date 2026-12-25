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
}
