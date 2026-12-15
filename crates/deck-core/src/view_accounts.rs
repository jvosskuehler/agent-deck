//! Die Konten im Anzeigemodell (`view.rs`): Pille an der Kachel, Liste in der Leiste und
//! im Einstellungsfenster, Hinweis bei erreichtem Limit. Gerechnet in `accounts_view.rs`.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::view::UsageView;

/// Das Konto eines Agenten auf seiner Kachel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TileAccount {
    /// Konto, unter dem der Agent läuft (`main`, `a2` …).
    pub id: String,
    pub label: String,
    /// Stelle des Kontos in der Kontenliste: daraus wird seine Farbe.
    pub index: u32,
    /// Auf dieses Konto festgelegt: folgt dem Standard nicht.
    pub pinned: bool,
    /// Der Agent zieht um: Name des Zielkontos. `None` = er bleibt, wo er ist.
    pub moving_to: Option<String>,
    /// Der Umzug wartet, bis die laufende Antwort zu Ende ist.
    pub after_answer: bool,
    /// Das Limit des Kontos ist erreicht.
    pub full: bool,
}

/// Ein Konto in der Leiste und im Einstellungsfenster.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AccountView {
    pub id: String,
    pub label: String,
    /// Stelle in der Liste (Farbe); das Hauptkonto hat 0.
    pub index: u32,
    pub is_default: bool,
    /// Angemeldet? Ein neues Konto ist es erst, wenn `claude auth login` durch ist.
    pub signed_in: bool,
    /// E-Mail der Anmeldung, klein; `None` = unbekannt.
    pub mail: Option<String>,
    /// Wie viele offene Agenten unter diesem Konto laufen.
    pub agents: u32,
    /// Nutzung dieses Kontos; `None`, solange es nicht angemeldet ist.
    pub usage: Option<UsageView>,
}

/// Hinweis über der Leiste: das Limit des Standardkontos ist erreicht.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AccountNotice {
    pub text: String,
    /// Konto, auf das ein Klick wechselt (`set_default_account`); `None` = keines frei.
    pub target_id: Option<String>,
    pub target_label: Option<String>,
}
