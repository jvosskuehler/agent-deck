//! Rohtext und geglätteter Text je Diktat, damit sich auswerten lässt, ob das Glätten hilft.
//! Nur mit `dictation_samples: true` in `deck_settings.json` (ohne Zeile im
//! Einstellungsfenster), nur lokal und nie ins Log: Diktate können alles enthalten.

use std::io;
use std::path::Path;

use serde_json::{Value, json};
use tauri::AppHandle;

use crate::applog::note;
use crate::state::{lock, shared};

pub const SETTING: &str = "dictation_samples";
const FILE: &str = "dictation-samples.jsonl";
/// Ältere Proben fallen heraus, die Datei wächst nicht ohne Ende.
const KEEP: usize = 1000;

/// `polished` = `None`: Claude hat nicht geglättet (Fehler, Zeitüberschreitung, keine Korrektur).
pub fn record(app: &AppHandle, raw: &str, polished: Option<&str>) {
    let (on, dir) = {
        let s = shared(app);
        let d = lock(&s.deck);
        (d.store.settings.get(SETTING).and_then(Value::as_bool).unwrap_or(false), d.paths.app_dir.clone())
    };
    if !on {
        return;
    }
    let line = json!({ "at": crate::now(), "raw": raw, "polished": polished }).to_string();
    if let Err(e) = append(&dir.join(FILE), &line, KEEP) {
        note(format!("Diktat-Proben: nicht geschrieben ({e})"));
    }
}

fn append(path: &Path, line: &str, keep: usize) -> io::Result<()> {
    let old = std::fs::read_to_string(path).unwrap_or_default();
    let mut lines: Vec<&str> = old.lines().filter(|l| !l.trim().is_empty()).collect();
    lines.push(line);
    let body = lines[lines.len().saturating_sub(keep)..].join("\n") + "\n";
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, body)?;
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_samples_stay_and_the_oldest_fall_out() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        for i in 0..5 {
            append(&path, &format!("{{\"n\":{i}}}"), 3).unwrap();
        }
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{\"n\":2}\n{\"n\":3}\n{\"n\":4}\n");
    }
}
