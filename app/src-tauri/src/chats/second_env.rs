//! Die zweite Umgebung im Deck: neben der eingestellten (`Deck::env`) kann ein Agent in der
//! anderen laufen, etwa ein einzelner unter Windows für Claude in Chrome (das geht aus WSL
//! nicht), während die übrigen in WSL arbeiten. Welcher wo läuft, weiß `WtHost::env_of`.
//!
//! Ein laufender Chat wechselt die Umgebung nicht: Transcript, Pfade darin und Memory
//! gehören zu Claudes Ordner der einen Seite.

use std::collections::BTreeMap;
use std::path::PathBuf;

use deck_core::account_rules::with_pin;
use deck_core::accounts::{MAIN, SlotAccount};
use deck_core::restore::Env;
use deck_core::wsl::AgentEnv;

use crate::deck::Deck;

/// Darf das Deck die zweite Umgebung im Hintergrund lesen? Windows immer; eine Distro nur,
/// solange sie ohnehin läuft: wer nur unter Windows arbeitet, bei dem startete das Deck sie
/// sonst und hielte sie wach. Direkt vor jedem Lesen fragen, nie einen alten Stand nehmen.
/// Ruft `wsl.exe`, darum nicht unter der Sperre des Decks.
pub fn readable(other: &AgentEnv) -> bool {
    other.wsl().is_none_or(|w| deck_services::wsl_cli::is_running(&deck_services::wsl_cli::WslExe, &w.distro))
}

/// Startet eine neue Session in `env` in diesem Ordner? Ist Windows eingestellt, dort in
/// jedem, wie beim ＋: der Ordner der Reihe darf auch in einer Distro liegen.
pub fn starts_in(default: &AgentEnv, env: &AgentEnv, folder: &str) -> bool {
    env.opens(folder) || (*default == AgentEnv::Windows && *env == AgentEnv::Windows)
}

/// Claudes Ordner `projects` einer Umgebung.
pub fn projects_of(env: &AgentEnv) -> Option<PathBuf> {
    match env {
        AgentEnv::Wsl(w) => Some(PathBuf::from(w.claude_dir()?).join("projects")),
        AgentEnv::Remote(r) => Some(PathBuf::from(r.projects_dir())),
        AgentEnv::Windows => Some(deck_core::claude::summary_cache::projects_dir()),
    }
}

impl Deck {
    /// Verbrauch aller Sitzungen auf dem Server, für den Kostendienst.
    pub fn server_costs(&self) -> Option<PathBuf> {
        self.remote.env.as_ref()?.remote().map(|r| PathBuf::from(r.costs_dir()))
    }

    /// Die Umgebungen, in denen neue Agenten starten können, die eingestellte zuerst.
    pub fn envs(&self) -> Vec<Env> {
        std::iter::once(self.env.kind()).chain(self.other.iter().chain(&self.remote.env).map(AgentEnv::kind)).collect()
    }

    pub fn env_by(&self, kind: Env) -> Option<&AgentEnv> {
        std::iter::once(&self.env).chain(&self.other).chain(&self.remote.env).find(|e| e.kind() == kind)
    }

    /// Die Umgebung, in der der Agent im Slot läuft: für Pfade von ihm und an ihn. Gibt es
    /// sie nicht mehr, die eingestellte.
    pub fn env_of_slot(&self, slot: &str) -> &AgentEnv {
        self.env_by(self.wt.env_of(slot)).unwrap_or(&self.env)
    }

    /// Angezeigte Agenten, die nicht in der eingestellten Umgebung laufen (Marke der Kachel).
    pub(crate) fn other_envs(&self, slots: impl Iterator<Item = String>) -> BTreeMap<String, Env> {
        let default = self.wt.default_env();
        slots.map(|s| (self.wt.env_of(&s), s)).filter(|(e, _)| *e != default).map(|(e, s)| (s, e)).collect()
    }

    /// Läuft der Agent unter einer Anmeldung, über die das Deck nichts weiß? So ist es in der
    /// zweiten Umgebung; auf dem Server laufen die Konten des Laptops.
    pub(crate) fn other_sign_in(&self, slot: &str) -> bool {
        let env = self.wt.env_of(slot);
        env != Env::Remote && env != self.wt.default_env()
    }

    /// Kann eine neue Session in dieser Umgebung in dem Ordner starten ([`starts_in`])?
    pub fn can_start(&self, env: Env, folder: &str) -> bool {
        self.env_by(env).is_some_and(|e| starts_in(&self.env, e, folder))
    }

    /// Jeden laufenden Agenten in WSL auf das Hauptkonto festlegen. Beim Start geschieht das nur, wenn
    /// Windows eingestellt war; ein älterer Agent hat noch keinen Eintrag.
    pub(crate) fn pin_wsl_agents(&mut self) {
        for slot in self.wt.alive_slots().into_keys() {
            if self.wt.env_of(&slot) == Env::Wsl && !self.wt.is_closing(&slot) {
                self.store.set_slot_account(&slot, self.wsl_account());
            }
        }
    }

    /// Weitere Konten gibt es nur unter Windows. Ein Agent in WSL ist auf das Hauptkonto
    /// festgelegt, sonst zöge er auf ein anderes Standardkonto um.
    pub(crate) fn wsl_account(&self) -> Option<SlotAccount> {
        with_pin(None, Some(MAIN)).filter(|_| self.accounts_enabled())
    }

    /// Sessions, die nicht in der eingestellten Umgebung laufen: ihre Transcripts liegen woanders.
    pub(crate) fn other_sessions(&self) -> std::collections::HashMap<String, Env> {
        let default = self.wt.default_env();
        self.shown_slots
            .iter()
            .map(|s| (s, self.wt.env_of(s)))
            .filter(|(_, e)| *e != default)
            .filter_map(|(s, e)| Some((self.states.get(s)?.get("session_id")?.as_str()?.to_string(), e)))
            .collect()
    }
}
