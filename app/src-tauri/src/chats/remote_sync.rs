//! Schalter und Ordner für den Abgleich mit dem Server (`deck_services::remote::sync`).

use std::path::Path;

use deck_core::remote::Remote;
use deck_core::remote::sync::{FOLDERS, SYNC};
use deck_core::wsl::AgentEnv;
use deck_services::remote::sync::files::Layout;
use serde_json::Value;

use crate::applog::note;
use crate::deck::Deck;

impl Deck {
    /// Nach einem anderen Server, Repos-Ordner oder Schalter. Ohne Repos-Ordner ruht der
    /// Abgleich: an ihm hängt, welche Erinnerung wohin gehört.
    pub(crate) fn refresh_sync(&self) {
        let Some(hub) = &self.remote.hub else { return };
        let remote = self.remote.env.as_ref().and_then(AgentEnv::remote).filter(|_| self.sync_wanted());
        hub.set_sync(remote.zip(self.repos_root.as_ref()).map(|(r, root)| self.sync_layout(r.clone(), root)));
    }

    /// Regeln, Erinnerungen und Projekte mit dem Server abgleichen? Ohne Eintrag ja.
    fn sync_wanted(&self) -> bool {
        self.store.settings.get(SYNC).and_then(Value::as_bool).unwrap_or(true)
    }

    fn sync_layout(&self, remote: Remote, root: &Path) -> Layout {
        let folders = self.store.settings.get(FOLDERS).and_then(Value::as_array).into_iter().flatten().filter_map(|v| v.as_str().map(String::from)).collect();
        Layout::new(deck_core::paths::claude_dir(), deck_core::paths::home_dir().to_string_lossy().into_owned(), root.to_string_lossy().into_owned(), remote, folders)
    }

    pub fn set_remote_sync(&mut self, on: bool) {
        self.put(SYNC, on.into());
        note(format!("Abgleich mit dem Server {}", if on { "an" } else { "aus" }));
        self.apply_remote();
    }
}
