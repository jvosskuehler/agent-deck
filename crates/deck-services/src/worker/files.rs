//! Lesen und Schreiben der Arbeiter-Dateien: Zustand (atomar), Ergebnis, Ereignisprotokoll.
//!
//! Das Ereignisprotokoll hält nur Typ, Zeit und Zahlen, nie Text aus Verlauf oder Auftrag.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::PathBuf;

use deck_core::paths::{atomic_write, load_json, save_json};
use deck_core::worker::limits::Limits;
use deck_core::worker::record::WorkerRecord;
use serde_json::{Map, Value, json};

use super::places::Places;

/// Ab dieser Größe fängt das Ereignisprotokoll neu an.
const EVENTS_MAX_BYTES: u64 = 2 * 1024 * 1024;

pub fn read_record(places: &Places, name: &str) -> Option<WorkerRecord> {
    load_json(&places.record(name)).as_ref().and_then(WorkerRecord::parse)
}

pub fn write_record(places: &Places, rec: &WorkerRecord) -> io::Result<()> {
    save_json(&places.record(&rec.name), &rec.to_json())
}

pub fn write_result(places: &Places, name: &str, text: &str) -> io::Result<()> {
    atomic_write(&places.result(name), text.as_bytes())
}

/// Eine Zeile ins Ereignisprotokoll: `t`, `type` und die Zahlen aus `fields`.
pub fn log_event(places: &Places, name: &str, t: f64, kind: &str, fields: Value) {
    let path = places.events(name);
    if fs::metadata(&path).is_ok_and(|m| m.len() > EVENTS_MAX_BYTES) {
        let _ = fs::remove_file(&path);
    }
    let mut line = Map::new();
    line.insert("t".into(), json!((t * 1000.0).round() / 1000.0));
    line.insert("type".into(), json!(kind));
    if let Value::Object(extra) = fields {
        line.extend(extra);
    }
    let _ = fs::create_dir_all(&places.workers);
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(f, "{}", Value::Object(line));
    }
}

/// Alle Zustandsdateien, nach Name sortiert.
pub fn all_records(places: &Places) -> Vec<WorkerRecord> {
    let Ok(dir) = fs::read_dir(&places.workers) else { return Vec::new() };
    let mut out: Vec<WorkerRecord> = dir
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().strip_suffix(".json")?.to_string();
            (!name.contains('.')).then(|| read_record(places, &name)).flatten()
        })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// Die nächste wartende Nachricht von `send` (älteste zuerst); sie wird dabei entfernt.
pub fn take_inbox(places: &Places, name: &str) -> Option<String> {
    let dir = places.inbox(name);
    let mut files: Vec<PathBuf> = fs::read_dir(&dir).ok()?.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")).collect();
    files.sort();
    let first = files.into_iter().next()?;
    let text = load_json(&first).and_then(|v| v.get("text").and_then(Value::as_str).map(String::from));
    let _ = fs::remove_file(&first);
    text
}

/// Der Auftrag von `switch`: `Some(None)` = bestes Konto, `Some(Some(id))` = dieses.
pub fn take_switch_request(places: &Places, name: &str) -> Option<Option<String>> {
    let path = places.switch_request(name);
    let v = load_json(&path);
    fs::remove_file(&path).ok()?;
    Some(v.and_then(|v| v.get("to").and_then(Value::as_str).map(String::from)))
}

/// Der Auftrag; nach einem fertigen Lauf braucht ihn niemand mehr, sonst setzt `resume` damit fort.
pub fn remove_spec(places: &Places, name: &str) {
    let _ = fs::remove_file(places.spec(name));
}

/// Die geltenden Grenzen; `settings` = `deck_settings.json` (früherer Ort).
pub fn read_limits(places: &Places, settings: &Map<String, Value>) -> Limits {
    Limits::read(load_json(&places.limits).as_ref(), settings)
}

/// Aufträge an einen laufenden Arbeiter.
pub fn remove_run_files(places: &Places, name: &str) {
    let _ = fs::remove_file(places.switch_request(name));
    if let Ok(dir) = fs::read_dir(places.inbox(name)) {
        for e in dir.flatten() {
            let _ = fs::remove_file(e.path());
        }
    }
    let _ = fs::remove_dir(places.inbox(name));
}
