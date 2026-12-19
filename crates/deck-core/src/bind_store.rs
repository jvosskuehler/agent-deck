//! Persistenz rund um die Fenster-Bindung: welches Fenster (A, B, C …) auf welches Repo
//! zeigt (bindings.json), welches Effort je Slot zuletzt gesetzt war (slot_effort.json),
//! zugewiesene Tickets, Panel-Einstellungen und die gezogenen Reihenfolgen.
//!
//! Alle Dateien werden selbstheilend geladen (kaputt/fehlt → leer, Müll-Einträge
//! fliegen raus) und atomar geschrieben. Ein Schreibfehler ist nicht tödlich: das Deck
//! läuft weiter, nur überlebt die Änderung den nächsten Start nicht.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use crate::accounts::{SLOT_FILE, SlotAccount};
use crate::deck_settings;
use crate::model_limit::{SLOT_MODEL_FILE, SlotModel};
use crate::paths::{
    BINDINGS_FILE, EFFORT_FILE, ORDER_FILE, SETTINGS_FILE, TICKETS_FILE, WIN_ORDER_FILE, load_json, save_json,
};

/// Die Laufzeitdaten der Bindung. Die Felder mutiert der Aufrufer direkt und ruft danach
/// das passende `save_*`.
#[derive(Debug, Clone, Default)]
pub struct BindStore {
    dir: PathBuf,
    /// Fenster-Buchstabe → Repo-Name.
    pub bindings: BTreeMap<String, String>,
    /// Slot → gemerktes Effort. Nur so ist ultracode von xhigh unterscheidbar: die
    /// statusLine meldet für beide `xhigh`.
    pub effort: BTreeMap<String, String>,
    /// Slot → zugewiesene Ticket-ID (Anzeige auf der Karte).
    pub tickets: BTreeMap<String, String>,
    /// Panel-weite Einstellungen (`repos_root`, `appearance`, `jump_hotkey` …), schon auf
    /// die aktuelle Version gebracht (`deck_settings::migrate`).
    pub settings: Map<String, Value>,
    /// Fenster-Buchstabe → vom Nutzer gezogene Kachel-Reihenfolge.
    pub order: BTreeMap<String, Vec<String>>,
    /// Gezogene Reihenfolge der Repo-Blöcke, als REPO-Namen (der Buchstabe wird beim
    /// Schließen frei und neu vergeben). Darf mehr Repos nennen, als offen sind.
    pub win_order: Vec<String>,
    /// Slot → Konto, unter dem sein claude läuft, und ob er darauf festgelegt ist
    /// (`slot_account.json`, `deck_core::accounts`). Kein Eintrag = Hauptkonto.
    pub slot_accounts: BTreeMap<String, SlotAccount>,
    /// Slot → gewünschtes Modell, solange er auf Opus ausweicht (`slot_model.json`).
    pub slot_models: BTreeMap<String, SlotModel>,
}

impl BindStore {
    /// Alle Dateien aus `dir` (dem App-Ordner) laden.
    pub fn load(dir: &Path) -> BindStore {
        BindStore::load_with_home(dir, &crate::paths::home_dir())
    }

    /// Wie [`BindStore::load`], mit eigenem Heimatordner für die Migration (Tests).
    pub fn load_with_home(dir: &Path, home: &Path) -> BindStore {
        let mut s = BindStore { dir: dir.to_path_buf(), ..Default::default() };
        s.bindings = s.load_bindings();
        s.effort = string_map(load_json(&s.path(EFFORT_FILE)), |v| v.as_str().map(String::from));
        s.tickets = string_map(load_json(&s.path(TICKETS_FILE)), |v| {
            v.as_str().filter(|t| !t.trim().is_empty()).map(String::from)
        });
        s.settings = s.load_settings(home);
        s.order = s.load_order();
        s.win_order = s.load_win_order();
        s.slot_accounts = match load_json(&s.path(SLOT_FILE)) {
            Some(Value::Object(m)) => m.into_iter().filter_map(|(k, v)| serde_json::from_value(v).ok().map(|a| (k, a))).collect(),
            _ => BTreeMap::new(),
        };
        s.slot_models = match load_json(&s.path(SLOT_MODEL_FILE)) {
            Some(Value::Object(m)) => m.into_iter().filter_map(|(k, v)| serde_json::from_value(v).ok().map(|a| (k, a))).collect(),
            _ => BTreeMap::new(),
        };
        s
    }

    /// `deck_settings.json` laden und auf die aktuelle Version bringen; hat die Migration
    /// etwas eingetragen, steht es sofort in der Datei. Sonst hielte die nächste Änderung
    /// (etwa die Andockkante) eine neue Installation für eine bestehende.
    fn load_settings(&self, home: &Path) -> Map<String, Value> {
        let path = self.path(SETTINGS_FILE);
        let raw = std::fs::read(&path).ok();
        let mut settings = match raw.as_deref().and_then(|b| serde_json::from_slice::<Value>(b).ok()) {
            Some(Value::Object(m)) => m,
            _ => Map::new(),
        };
        let origin = deck_settings::origin(raw.as_deref());
        if deck_settings::migrate(&mut settings, origin, home) {
            self.save(SETTINGS_FILE, Value::Object(settings.clone()));
        }
        settings
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    fn save(&self, name: &str, value: Value) {
        let _ = save_json(&self.path(name), &value);
    }

    /// Erst-Start, kaputt oder kein Objekt → leer. Leere Bindungen fliegen beim Laden
    /// raus, und die bereinigte Datei wird zurückgeschrieben: ein altes Phantom ist nach
    /// dem Neustart weg.
    fn load_bindings(&self) -> BTreeMap<String, String> {
        let raw: Vec<(String, Value)> = match load_json(&self.path(BINDINGS_FILE)) {
            Some(Value::Object(m)) => m.into_iter().collect(),
            _ => Vec::new(),
        };
        let total = raw.len();
        let clean: BTreeMap<String, String> = raw
            .into_iter()
            .filter_map(|(w, v)| match v {
                Value::String(s) if !s.trim().is_empty() => Some((w, s)),
                _ => None,
            })
            .collect();
        if clean.len() != total {
            self.save(BINDINGS_FILE, to_object(&clean));
        }
        clean
    }

    /// Selbstheilend: nur Buchstaben mit einer Liste, darin nur nicht-leere Texte.
    fn load_order(&self) -> BTreeMap<String, Vec<String>> {
        let Some(Value::Object(m)) = load_json(&self.path(ORDER_FILE)) else {
            return BTreeMap::new();
        };
        m.into_iter()
            .filter_map(|(w, seq)| match seq {
                Value::Array(a) => Some((
                    w,
                    a.into_iter().filter_map(|s| s.as_str().filter(|s| !s.is_empty()).map(String::from)).collect(),
                )),
                _ => None,
            })
            .collect()
    }

    /// Selbstheilend: nur nicht-leere Texte, Doppelte raus.
    fn load_win_order(&self) -> Vec<String> {
        let Some(Value::Array(a)) = load_json(&self.path(WIN_ORDER_FILE)) else {
            return Vec::new();
        };
        let mut out: Vec<String> = Vec::new();
        for w in a {
            if let Value::String(s) = w
                && !s.is_empty()
                && !out.contains(&s)
            {
                out.push(s);
            }
        }
        out
    }

    pub fn save_bindings(&self) {
        self.save(BINDINGS_FILE, to_object(&self.bindings));
    }

    pub fn save_effort(&self) {
        self.save(EFFORT_FILE, to_object(&self.effort));
    }

    pub fn save_tickets(&self) {
        self.save(TICKETS_FILE, to_object(&self.tickets));
    }

    pub fn save_settings(&self) {
        self.save(SETTINGS_FILE, Value::Object(self.settings.clone()));
    }

    pub fn save_order(&self) {
        let m: Map<String, Value> = self
            .order
            .iter()
            .map(|(w, seq)| (w.clone(), Value::from(seq.clone())))
            .collect();
        self.save(ORDER_FILE, Value::Object(m));
    }

    pub fn save_slot_accounts(&self) {
        let m: Map<String, Value> =
            self.slot_accounts.iter().filter_map(|(s, a)| serde_json::to_value(a).ok().map(|v| (s.clone(), v))).collect();
        self.save(SLOT_FILE, Value::Object(m));
    }

    /// Den Eintrag eines Slots setzen (`None` = entfernen) und speichern, wenn sich etwas
    /// geändert hat.
    pub fn set_slot_account(&mut self, slot: &str, entry: Option<SlotAccount>) {
        let changed = match entry {
            Some(e) => self.slot_accounts.insert(slot.to_string(), e.clone()) != Some(e),
            None => self.slot_accounts.remove(slot).is_some(),
        };
        if changed {
            self.save_slot_accounts();
        }
    }

    /// Den Modell-Merker eines Slots setzen (`None` = entfernen) und speichern, wenn sich
    /// etwas geändert hat.
    pub fn set_slot_model(&mut self, slot: &str, entry: Option<SlotModel>) {
        let changed = match entry {
            Some(e) => self.slot_models.insert(slot.to_string(), e.clone()) != Some(e),
            None => self.slot_models.remove(slot).is_some(),
        };
        if changed {
            let m: Map<String, Value> = self.slot_models.iter().filter_map(|(s, a)| serde_json::to_value(a).ok().map(|v| (s.clone(), v))).collect();
            self.save(SLOT_MODEL_FILE, Value::Object(m));
        }
    }

    pub fn save_win_order(&self) {
        self.save(WIN_ORDER_FILE, Value::from(self.win_order.clone()));
    }
}

fn string_map(raw: Option<Value>, keep: impl Fn(&Value) -> Option<String>) -> BTreeMap<String, String> {
    match raw {
        Some(Value::Object(m)) => m.into_iter().filter_map(|(k, v)| keep(&v).map(|s| (k, s))).collect(),
        _ => BTreeMap::new(),
    }
}

fn to_object(m: &BTreeMap<String, String>) -> Value {
    Value::Object(m.iter().map(|(k, v)| (k.clone(), Value::from(v.clone()))).collect())
}
