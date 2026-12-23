//! In welcher Umgebung (Windows oder WSL) jeder Agent läuft. Die Einstellung sagt nur, wo
//! neue Agenten starten; ein einzelner kann in der anderen laufen (Menü der ＋-Karte).
//!
//! Gemerkt wird sie beim Öffnen des Fensters in `slot_env.json` neben `wt_hosts.json`, damit
//! ein neu gestartetes Deck die laufenden Agenten richtig einordnet, auch wenn inzwischen
//! die Einstellung gewechselt hat. Ein Slot ohne Eintrag (vor dieser Fassung geöffnet)
//! läuft in der eingestellten.

use std::path::{Path, PathBuf};

use deck_core::restore::Env;

use super::*;

const FILE: &str = "slot_env.json";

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

    /// Lässt sich in dieser Umgebung ein Fenster öffnen? Sonst steht es im Protokoll.
    pub(super) fn can_open(&self, env: Env, what: &str) -> bool {
        let ok = env == Env::Windows || self.setup.wsl_for(env).is_some();
        if !ok {
            note(format!("{what}: läuft in WSL, aber es ist keine Distro eingerichtet, nicht gestartet"));
        }
        ok
    }

    pub(super) fn remember_env(&mut self, slot: &str, env: Env) {
        self.envs.set(slot, env);
    }
}
