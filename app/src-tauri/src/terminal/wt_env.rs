//! In welcher Umgebung (Windows, WSL oder Server) jeder Agent läuft. Die Einstellung sagt nur, wo
//! neue Agenten starten; ein einzelner kann in der anderen laufen (Menü der ＋-Karte).
//!
//! Gemerkt wird sie beim Öffnen des Fensters in `slot_env.json` neben `wt_hosts.json`, damit
//! ein neu gestartetes Deck die laufenden Agenten richtig einordnet, auch wenn inzwischen
//! die Einstellung gewechselt hat. Fehlt der Eintrag zu einem laufenden Agenten (vor dieser
//! Fassung geöffnet), sagt es das Programm in seinem Fenster ([`WtHost::learn_envs`]).

use std::path::{Path, PathBuf};

use deck_core::restore::Env;

use super::*;

const FILE: &str = "slot_env.json";

/// Steht im Fenster eines WSL-Agenten, wo sonst PowerShell steht.
const WSL_STARTER: &str = "deck-wsl.exe";

#[derive(Debug, Default)]
pub(super) struct SlotEnvs {
    file: PathBuf,
    map: BTreeMap<String, Env>,
}

impl SlotEnvs {
    pub(super) fn load(hosts_file: &Path) -> SlotEnvs {
        let file = hosts_file.with_file_name(FILE);
        let map = match load_json(&file) {
            Some(Value::Object(m)) => m.into_iter().filter_map(|(slot, v)| Some((slot, Env::parse(v.as_str()?)?))).collect(),
            _ => BTreeMap::new(),
        };
        SlotEnvs { file, map }
    }

    fn set(&mut self, slot: &str, env: Env) {
        if self.map.insert(slot.to_string(), env) == Some(env) {
            return;
        }
        let v = self.map.iter().map(|(s, e)| (s.clone(), Value::from(e.key()))).collect();
        if let Err(e) = save_json(&self.file, &Value::Object(v)) {
            note(format!("Umgebung von {slot} nicht gespeichert ({:?})", e.kind()));
        }
    }
}

impl WtHost {
    /// Wo neue Agenten starten.
    pub fn default_env(&self) -> Env {
        self.setup.default_env()
    }

    /// Wo der Agent im Slot läuft.
    pub fn env_of(&self, slot: &str) -> Env {
        self.envs.map.get(slot).copied().unwrap_or_else(|| self.default_env())
    }

    /// Lässt sich in dieser Umgebung ein Fenster öffnen?
    pub fn has_env(&self, env: Env) -> bool {
        match env {
            Env::Windows => true,
            Env::Wsl => self.setup.wsl_for(env).is_some(),
            Env::Remote => self.setup.remote.is_some(),
        }
    }

    /// Wie [`WtHost::has_env`]; ein Nein steht im Protokoll.
    pub(super) fn can_open(&self, env: Env, what: &str) -> bool {
        let ok = self.has_env(env);
        if !ok {
            let missing = if env == Env::Remote { "auf einem Server, aber es ist keiner" } else { "in WSL, aber es ist keine Distro" };
            note(format!("{what}: läuft {missing} eingerichtet, nicht gestartet"));
        }
        ok
    }

    pub fn set_remote(&mut self, remote: Option<crate::wt_setup::RemoteLaunch>) {
        self.setup.remote = remote;
    }

    /// Nur umtragen, vor dem Neustart in der anderen Umgebung (`to_server.rs`).
    pub(crate) fn set_env(&mut self, slot: &str, env: Env) {
        self.envs.set(slot, env);
    }

    pub(super) fn remember_env(&mut self, slot: &str, env: Env) {
        // Hier und nicht über das Alter der Shell (`Deck::drop_inherited`): der Agent auf dem
        // Server ist womöglich älter als sein Fenster. Seinen Stand schickt der Server neu.
        if env == Env::Remote {
            deck_core::slot_state::clear_state(&self.setup.state_dir, slot);
        } else if let Some(l) = &self.setup.remote {
            // Läuft dort noch eine Sitzung ohne Fenster, meldete sie sonst auf dieser Kachel.
            l.hub.detach(slot);
        }
        self.envs.set(slot, env);
    }

    /// Laufende Agenten ohne Eintrag nach dem Programm hinter ihrer PID einordnen.
    pub(super) fn learn_envs(&mut self, alive: &BTreeMap<String, u32>) {
        let unknown: Vec<(&String, &u32)> = alive.iter().filter(|(s, _)| !self.envs.map.contains_key(*s)).collect();
        if unknown.is_empty() {
            return;
        }
        let Some(procs) = self.fx.procs.list() else { return };
        for (slot, pid) in unknown {
            let Some(p) = procs.iter().find(|p| p.pid == *pid) else { continue };
            let env = if p.exe.eq_ignore_ascii_case(WSL_STARTER) { Env::Wsl } else { Env::Windows };
            self.envs.set(slot, env);
        }
    }
}
