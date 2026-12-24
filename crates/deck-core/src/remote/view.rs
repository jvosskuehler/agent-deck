//! Der Abschnitt „Server“ im Einstellungsfenster.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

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
    /// `null` = noch nicht bekannt.
    pub login_ok: Option<bool>,
    /// Bis wann die Anmeldung gilt (Unix-Sekunden).
    pub login_until: Option<f64>,
    /// Agenten, die gerade auf dem Server laufen.
    pub sessions: u32,
}
