//! Die Umgebungen, in denen ein Agent laufen kann, als bloßer Name (Dateien,
//! Menü-IDs, Ansicht). Was die Umgebung kann, steht in [`crate::wsl::AgentEnv`].

use serde::{Deserialize, Serialize};

/// Wo ein Agent läuft (`deck_core::wsl::AgentEnv`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum Env {
    #[default]
    Windows,
    Wsl,
    /// Ein Linux-Server über ssh (`deck_core::remote`).
    Remote,
}

impl Env {
    /// Der Name in Dateien und Menü-IDs (wie in `restore.json`).
    pub fn key(self) -> &'static str {
        match self {
            Env::Windows => "windows",
            Env::Wsl => "wsl",
            Env::Remote => "remote",
        }
    }

    pub fn parse(s: &str) -> Option<Env> {
        match s {
            "windows" => Some(Env::Windows),
            "wsl" => Some(Env::Wsl),
            "remote" => Some(Env::Remote),
            _ => None,
        }
    }

    /// Der Name in der Oberfläche.
    pub fn label(self) -> &'static str {
        match self {
            Env::Windows => "Windows",
            Env::Wsl => "WSL",
            Env::Remote => "Server",
        }
    }
}
