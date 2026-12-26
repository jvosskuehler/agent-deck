//! Was ein Chat auf dem Server vom Laptop holen kann (`deck-laptop`), und was von dort
//! zurückkommt.
//!
//! Der Server legt eine Frage ab, `deck-server feed` reicht sie weiter ([`Ask`]), das Deck
//! schickt die Antwort mit `deck-server bring`. Fertige Arbeit kommt von selbst zurück: der
//! Server hält je Branch fest, was nur er hat ([`OUT`]), und der Laptop holt es als `server/…`.

use serde::{Deserialize, Serialize};

use super::super::is_plain_path;
use super::super::moving::{Checkout, Placed};

/// Refs auf dem Server mit Arbeit, die der Laptop noch nicht hat.
pub const OUT: &str = "refs/agent-deck/out";
/// Dieselben auf dem Laptop.
pub const IN: &str = "refs/remotes/server";
/// Hinter dem Branch: der Stand samt nicht Committetem.
pub const OPEN: &str = "+open";
/// Der Befehl im PATH der Chats auf dem Server.
pub const COMMAND: &str = "deck-laptop";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "want", rename_all = "snake_case")]
pub enum Want {
    /// Alle Checkouts unter dem Repos-Ordner.
    List,
    /// Einen davon herbringen, mit Branch und nicht Committetem.
    Checkout { path: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Ask {
    pub id: String,
    #[serde(flatten)]
    pub want: Want,
}

/// Ein Checkout auf dem Laptop in der Liste.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Local {
    pub path: String,
    pub branch: String,
}

/// Erste Datei im `tar` von `deck-server bring`; das Paket mit den Commits liegt daneben.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Bring {
    pub id: String,
    pub repos_root: String,
    #[serde(default)]
    pub checkout: Option<Checkout>,
    #[serde(default)]
    pub list: Vec<Local>,
    /// Nicht leer = der Laptop konnte nicht.
    #[serde(default)]
    pub problem: String,
}

/// Was der wartende Befehl zu lesen bekommt.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Answer {
    #[serde(default)]
    pub placed: Option<Placed>,
    #[serde(default)]
    pub list: Vec<Local>,
    #[serde(default)]
    pub problem: String,
}

pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 40 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// Ein Weg unter dem Repos-Ordner, wie ihn der Server nennen darf: nie hinaus.
pub fn inside(path: &str) -> Option<String> {
    let p = path.trim().trim_end_matches('/').trim_start_matches("./");
    (!p.is_empty() && !p.starts_with('/') && !p.contains(['\\', ':']) && is_plain_path(&format!("/{p}"))).then(|| p.to_string())
}

/// Ein Repo, das es auf dem Server auch geben soll.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Repo {
    /// Unter dem Repos-Ordner.
    pub path: String,
    /// Ohne Zugangsdaten.
    pub origin: String,
}

/// `deck-server repos`: fehlende klonen, saubere auf den Stand von origin bringen.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Repos {
    pub root: String,
    pub all: Vec<Repo>,
    /// Name und E-Mail für Commits; der Server nimmt sie, wenn er selbst keine hat.
    #[serde(default)]
    pub author: Option<(String, String)>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Refreshed {
    pub cloned: Vec<String>,
    /// Weg und Grund.
    pub failed: Vec<(String, String)>,
}

/// Ein Port, auf dem in einer Sitzung etwas zuhört.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Port {
    pub port: u16,
    pub session: String,
}

/// Ports darunter gehören dem System, darüber vergibt Linux sie von selbst (Hilfsprogramme).
pub fn worth_forwarding(port: u16) -> bool {
    (1024..32768).contains(&port)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_server_can_only_name_folders_below_the_repos() {
        assert_eq!(inside("wt/4500-api/").as_deref(), Some("wt/4500-api"));
        assert_eq!(inside("./api").as_deref(), Some("api"));
        for bad in ["", "/etc", "../x", "a/../../x", r"a\..\x", "C:/x", "."] {
            assert_eq!(inside(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_question_is_one_flat_line() {
        let a = Ask { id: "x1".into(), want: Want::Checkout { path: "api".into() } };
        let s = serde_json::to_string(&a).unwrap();
        assert_eq!(s, r#"{"id":"x1","want":"checkout","path":"api"}"#);
        assert_eq!(serde_json::from_str::<Ask>(&s).unwrap(), a);
    }
}
