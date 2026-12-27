//! Die laufenden Chats dieses Rechners aus Claude Codes eigener Liste
//! (`~/.claude/sessions/<pid>.json`, alle Konten teilen sie), dazu Slot, Modus und Titel aus
//! den Zustandsdateien des Decks. Die Liste gehört Claude Code: alles tolerant lesen.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::Chat;
use crate::claude::settings::BYPASS_MODE;
use crate::claude::summary_cache::{deck_title, summary_dir};
use crate::field::number;
use crate::paths::load_json;

/// Ein Chat, dem sich hier etwas zustellen lässt.
#[derive(Clone, PartialEq, Eq)]
pub struct Running {
    pub chat: Chat,
    /// Unix-Socket, unter Windows eine Named Pipe.
    pub inbox: String,
    /// Schlüssel zum Postfach; unter Windows nimmt es ohne ihn nichts an.
    pub key: Option<String>,
    /// Fragt er nicht nach Berechtigungen? `None` = unbekannt.
    pub bypass: Option<bool>,
}

impl std::fmt::Debug for Running {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Running({:?}, bypass {:?})", self.chat, self.bypass)
    }
}

struct Known {
    slot: String,
    bypass: Option<bool>,
    ts: f64,
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn slots(states: &[PathBuf]) -> HashMap<String, Known> {
    let mut out: HashMap<String, Known> = HashMap::new();
    for e in states.iter().filter_map(|d| fs::read_dir(d).ok()).flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Some(slot) = name.strip_suffix(".json").filter(|s| !s.contains('.')) else { continue };
        let Some(v) = load_json(&e.path()) else { continue };
        let (id, mode) = (text(&v, "session_id"), text(&v, "mode"));
        let ts = number(v.get("ts")).unwrap_or(0.0);
        // Ein geschlossener Slot nennt seine letzte Session weiter: der jüngste gilt.
        if !id.is_empty() && out.get(id).is_none_or(|k| k.ts < ts) {
            out.insert(id.into(), Known { slot: slot.into(), bypass: (!mode.is_empty()).then(|| mode == "bypass"), ts });
        }
    }
    out
}

fn key_of(files: &[String], dir: &Path, pid: u64) -> Option<String> {
    let start = format!("{pid}.");
    let file = files.iter().find(|f| f.starts_with(&start) && f.ends_with(".key"))?;
    load_json(&dir.join(file))?.get("peerToken")?.as_str().map(String::from)
}

/// `line`: Kommandozeile eines laufenden Prozesses, leer = nicht lesbar, `None` = es gibt ihn
/// nicht. `states`: Zustandsordner des Decks.
pub fn running(claude_dir: &Path, states: &[PathBuf], line: &dyn Fn(u32) -> Option<String>) -> Vec<Running> {
    let dir = claude_dir.join("sessions");
    let files: Vec<String> = fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    let slots = slots(states);
    let mut out = Vec::new();
    for f in files.iter().filter(|f| f.ends_with(".json")) {
        let Some(v) = load_json(&dir.join(f)) else { continue };
        let (id, inbox) = (text(&v, "sessionId"), text(&v, "messagingSocketPath"));
        let Some(pid) = v.get("pid").and_then(Value::as_u64).filter(|_| !id.is_empty() && !inbox.is_empty()) else { continue };
        let Some(line) = u32::try_from(pid).ok().and_then(line) else { continue };
        let known = slots.get(id);
        // Ein auf Vorrat gestarteter Chat ohne Auftrag und die Zusammenfassungen des Decks
        // (`--safe-mode`) sind niemandes Gegenüber.
        let asked = v.get("promptedAt").is_some() || text(&v, "entrypoint") != "cli";
        if !asked || line.contains("--safe-mode") {
            continue;
        }
        let title = states.iter().find_map(|s| deck_title(&summary_dir(s), id)).unwrap_or_else(|| text(&v, "name").into());
        let by_line = || (!line.is_empty()).then(|| line.contains(BYPASS_MODE) || line.contains("--dangerously-skip-permissions"));
        out.push(Running {
            chat: Chat { id: id.into(), slot: known.map(|k| k.slot.clone()), title, busy: text(&v, "status") == "busy" },
            inbox: inbox.into(),
            key: key_of(&files, &dir, pid),
            bypass: match known {
                Some(k) => k.bypass,
                None => by_line(),
            },
        });
    }
    out.sort_by(|a, b| (a.chat.slot.is_none(), &a.chat.slot, &a.chat.title, &a.chat.id).cmp(&(b.chat.slot.is_none(), &b.chat.slot, &b.chat.title, &b.chat.id)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::claude::summary_cache::merge_cache;
    use crate::paths::save_json;
    use serde_json::json;

    fn entry(dir: &Path, pid: u32, v: Value) {
        let mut all = json!({"pid": pid, "messagingSocketPath": format!("/s/{pid}.sock"), "status": "idle", "entrypoint": "cli", "promptedAt": 1});
        all.as_object_mut().unwrap().extend(v.as_object().unwrap().clone());
        save_json(&dir.join(format!("sessions/{pid}.json")), &all).unwrap();
    }

    #[test]
    fn the_list_knows_slot_title_and_mode_and_leaves_out_what_is_no_partner() {
        let d = tempfile::tempdir().unwrap();
        let (claude, state) = (d.path().join("claude"), d.path().join("state"));
        entry(&claude, 1, json!({"sessionId": "s1", "name": "von Claude", "status": "busy"}));
        entry(&claude, 2, json!({"sessionId": "s2", "name": "Arbeiter", "entrypoint": "sdk-cli", "promptedAt": null}));
        entry(&claude, 3, json!({"sessionId": "tot"}));
        entry(&claude, 4, json!({"sessionId": "zusammenfassung", "entrypoint": "sdk-cli"}));
        entry(&claude, 5, json!({"sessionId": "ohne-postfach", "messagingSocketPath": ""}));
        let spare = json!({"pid": 6, "sessionId": "vorrat", "messagingSocketPath": "/s/6", "entrypoint": "cli"});
        save_json(&claude.join("sessions/6.json"), &spare).unwrap();
        save_json(&claude.join("sessions/1.ab12.key"), &json!({"peerToken": "geheim"})).unwrap();
        save_json(&state.join("A1.json"), &json!({"session_id": "s1", "mode": "auto", "ts": 1.0})).unwrap();
        save_json(&state.join("A2.json"), &json!({"session_id": "s1", "mode": "bypass", "ts": 2.0})).unwrap();
        save_json(&state.join("A2.live.json"), &json!({"session_id": "s2", "ts": 9.0})).unwrap();
        merge_cache(&summary_dir(&state), "s1", vec![("title", "vom Deck".into())]).unwrap();
        let line = |pid: u32| match pid {
            2 => Some("claude -p --permission-mode bypassPermissions".to_string()),
            3 => None,
            4 => Some("claude -p --safe-mode".into()),
            _ => Some(String::new()),
        };
        let all = running(&claude, &[state], &line);
        let short: Vec<_> = all.iter().map(|r| (r.chat.address(), r.chat.title.as_str(), r.chat.busy, r.bypass, r.key.as_deref())).collect();
        assert_eq!(short, [("A2".into(), "vom Deck", true, Some(true), Some("geheim")), ("s2".into(), "Arbeiter", false, Some(true), None)]);
        assert!(!format!("{all:?}").contains("geheim"));
    }
}
