//! Der Titel des Decks in Claude Codes `/resume`-Liste.
//!
//! `/resume` zeigt einen `custom-title` (`/rename`, Abzweigung), sonst den letzten
//! `ai-title` im Transcript. Ein `custom-title` stünde zusätzlich oben rechts im
//! Eingabefeld, ein `ai-title` nicht. Darum hängt das Deck seinen Titel als `ai-title` an.
//!
//! * **Nur an geschlossene Chats.** Ein laufendes Claude Code schreibt seinen eigenen
//!   `ai-title` alle paar Schritte neu ans Ende und überholt jeden fremden. Wird der Chat
//!   fortgesetzt, liest Claude Code den letzten `ai-title` ein und schreibt ab da den des
//!   Decks fort (geprüft mit Claude Code 2.1.340).
//! * **Ein `custom-title` bleibt.** Ob `/rename` oder Abzweigung: der Nutzer sieht ihn
//!   schon, und `/resume` zöge ihn dem `ai-title` ohnehin vor.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

use serde_json::{Value, json};

use crate::claude::session_copy::is_branch_name;

/// So viel vom Ende des Transcripts wird gelesen. Claude Code schreibt seine Titelzeilen
/// laufend mit, im letzten MB steht also jede, die noch gilt.
pub const TAIL_BYTES: u64 = 1 << 20;

/// Die Zeile, die ans Transcript soll, oder `None`, wenn der Titel schon passt, leer ist
/// oder ein `custom-title` gilt. `tail` ist das Ende des Transcripts.
pub fn line_to_append(tail: &[u8], session_id: &str, deck_title: &str) -> Option<String> {
    let title = deck_title.trim();
    if title.is_empty() || session_id.is_empty() {
        return None;
    }
    let mut last_ai = None;
    for v in title_entries(tail) {
        match v.get("type").and_then(Value::as_str) {
            Some("custom-title") => return None,
            Some("ai-title") if last_ai.is_none() => last_ai = v.get("aiTitle").and_then(Value::as_str).map(str::to_owned),
            _ => {}
        }
    }
    (last_ai.as_deref() != Some(title)).then(|| format!("{}\n", json!({"type": "ai-title", "aiTitle": title, "sessionId": session_id})))
}

/// Hat der Nutzer den Chat selbst benannt (`/rename`)? Claude Codes „… (Branch)“ zählt nicht.
pub fn has_own_name(tail: &[u8]) -> bool {
    title_entries(tail)
        .find(|v| v.get("type").and_then(Value::as_str) == Some("custom-title"))
        .and_then(|v| v.get("customTitle").and_then(Value::as_str).map(|t| !t.trim().is_empty() && !is_branch_name(t)))
        .unwrap_or(false)
}

/// Die letzten [`TAIL_BYTES`] eines Transcripts.
pub fn read_tail(path: &Path) -> io::Result<Vec<u8>> {
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    file.seek(SeekFrom::Start(len.saturating_sub(TAIL_BYTES)))?;
    let mut tail = Vec::new();
    file.take(TAIL_BYTES).read_to_end(&mut tail)?;
    Ok(tail)
}

/// Titelzeilen von hinten nach vorn. Die erste Zeile des Ausschnitts kann angeschnitten
/// sein und fällt dann beim Parsen heraus.
fn title_entries(tail: &[u8]) -> impl Iterator<Item = Value> + '_ {
    const MARKS: [&[u8]; 2] = [b"\"ai-title\"", b"\"custom-title\""];
    tail.split(|b| *b == b'\n')
        .rev()
        .filter(|line| MARKS.iter().any(|m| line.windows(m.len()).any(|w| w == *m)))
        .filter_map(|line| serde_json::from_slice::<Value>(line).ok())
}

/// Die Session-Id aus einer Datei in Claude Codes `sessions\`-Ordner: dort liegt je
/// laufendem Claude Code eine, beim Beenden räumt er sie weg.
pub fn running_session(file: &[u8]) -> Option<String> {
    let v: Value = serde_json::from_slice(file).ok()?;
    v.get("sessionId").and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_owned)
}

#[cfg(test)]
#[path = "resume_title_tests.rs"]
mod tests;
