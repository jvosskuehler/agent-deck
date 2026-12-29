//! Wo Arbeiter ihre Dateien haben: `slots\<name>` (Verknüpfung auf den Kontoordner) und
//! `workers\<name>.*` unter `%LOCALAPPDATA%\claude-agent-deck`, oder unter dem Ordner aus
//! [`HOME_ENV`]: Tests und Probeläufe, und auf dem Server der Ordner des jeweiligen Decks.
//!
//! `slots` liegt bewusst nicht unter `accounts`: eine Slot-Junction ist kein Konto.

use std::path::{Path, PathBuf};

use deck_core::accounts::WORKER_SLOTS;
use deck_core::worker::limits::LIMITS_FILE;

pub const HOME_ENV: &str = "AGENT_DECK_WORKER_HOME";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Places {
    pub slots: PathBuf,
    pub workers: PathBuf,
    /// Grenzen für alle Arbeiter (`deck_core::worker::limits`).
    pub limits: PathBuf,
}

impl Places {
    pub fn system() -> Places {
        let root = std::env::var_os(HOME_ENV).filter(|v| !v.is_empty()).map_or_else(deck_core::paths::app_dir, PathBuf::from);
        Places::under(&root)
    }

    pub fn under(root: &Path) -> Places {
        Places { slots: root.join(WORKER_SLOTS), workers: root.join("workers"), limits: root.join(LIMITS_FILE) }
    }

    pub fn slot(&self, name: &str) -> PathBuf {
        self.slots.join(name)
    }

    pub fn record(&self, name: &str) -> PathBuf {
        self.workers.join(format!("{name}.json"))
    }

    pub fn result(&self, name: &str) -> PathBuf {
        self.workers.join(format!("{name}.result.md"))
    }

    pub fn events(&self, name: &str) -> PathBuf {
        self.workers.join(format!("{name}.events.jsonl"))
    }

    pub fn spec(&self, name: &str) -> PathBuf {
        self.workers.join(format!("{name}.spec.json"))
    }

    /// Sperre, unter der alle Aufseher Platz und Konto vergeben.
    pub fn lock(&self) -> PathBuf {
        self.workers.join(".lock")
    }

    /// Weitere Nachrichten von `deck-worker send`, je eine Datei.
    pub fn inbox(&self, name: &str) -> PathBuf {
        self.workers.join(format!("{name}.inbox"))
    }

    /// Auftrag von `deck-worker switch`.
    pub fn switch_request(&self, name: &str) -> PathBuf {
        self.workers.join(format!("{name}.switch"))
    }

    /// Auftrag, stillzuhalten ([`crate::park`]).
    pub fn park(&self, name: &str) -> PathBuf {
        self.workers.join(format!("{name}.park"))
    }

    /// Liegt `dir` im Ordner der Slots? Ein so geerbtes `CLAUDE_CONFIG_DIR` ist kein Konto.
    pub fn holds(&self, dir: &Path) -> bool {
        let norm = |p: &Path| p.to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_lowercase();
        norm(dir).starts_with(&format!("{}\\", norm(&self.slots)))
    }
}
