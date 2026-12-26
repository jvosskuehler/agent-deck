//! Wonach Arbeiter auf dem Server ihr Konto wählen: Verbrauch und Grenzen des Laptops.
//! Beim Verbinden (erst dann ist die Uhr des Servers bekannt) und danach mit jedem Lebenszeichen des Servers, wenn sich etwas geändert hat.

use deck_core::claude::usage_live;
use deck_core::paths::SETTINGS_FILE;
use serde_json::{Map, Value, json};

use super::*;
use crate::usage::per_account::usage_cache;
use crate::worker::files::read_limits;
use crate::worker::places::Places;

impl Shared {
    pub(super) fn send_budget(&self, i: &mut Inner) {
        let Some(offset) = i.mirror.as_ref().map(|m| m.clock_offset).filter(|_| i.status.link == LinkState::Up && !i.accounts.is_empty()) else { return };
        let there = |ts: f64| ((ts - offset) * 1000.0).round() / 1000.0;
        let (mut usage, mut live) = (BTreeMap::new(), BTreeMap::new());
        for a in &i.accounts {
            let cache = load_json(&usage_cache(&self.paths.usage_dir, &a.id));
            if let Some(data) = cache.as_ref().and_then(|c| c.get("data")).filter(|d| d.is_object()) {
                let ts = cache.as_ref().and_then(|c| c.get("data_ts")).and_then(Value::as_f64).map(there);
                usage.insert(a.id.clone(), json!({"data": data, "data_ts": ts}));
            }
            if let Some(mut l) = usage_live::read(&self.paths.state_dir, &a.id) {
                l.ts = there(l.ts);
                live.insert(a.id.clone(), l.to_json());
            }
        }
        let settings = match load_json(&self.paths.app_dir.join(SETTINGS_FILE)) {
            Some(Value::Object(m)) => m,
            _ => Map::new(),
        };
        let limits = read_limits(&Places::under(&self.paths.app_dir), &settings).to_file(true);
        let now = ToServer::Budget { usage, live, limits };
        if i.budget.as_ref() != Some(&now) {
            i.send(now.clone());
            i.budget = Some(now);
        }
    }
}
