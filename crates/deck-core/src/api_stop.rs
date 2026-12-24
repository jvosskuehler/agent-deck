//! Wann eine Antwort mit einem API-Fehler endet, ohne dass ein Hook es meldet.
//!
//! Läuft ein Chat in sein Limit (oder scheitert die Anfrage sonst an der API), ruft Claude
//! Code nicht `Stop` auf, sondern `StopFailure` (Hooks-Referenz; den meldet `deck-report`
//! seit dieser Fassung). Agenten, die schon laufen, kennen den neuen Hook aber nicht, und
//! ältere Fassungen von Claude Code haben ihn nicht: ihre Zustandsdatei bliebe auf
//! `thinking`, die Kachel bis zu 15 Minuten blau, und ein Umzug auf ein anderes Konto
//! wartete genau dann, wenn man ihn braucht. Claude schreibt den Fehler aber ins
//! Transcript, und dort schaut das Deck nach.
//!
//! Die Regel: der Agent meldet Arbeit (`thinking`/`running`), der letzte Eintrag des
//! Gesprächs im Hauptverlauf ist eine Fehlermeldung der API (`isApiErrorMessage`), und
//! seit ihr kam keine Meldung eines Hooks mehr. Dann gilt die Antwort als zu Ende
//! (`done`, mit `stop_error`), nur in der Anzeige: die Datei gehört den Hooks.
//!
//! Was nach dem Fehler noch im Transcript landet (Kosten, Titel, Modus, Schnappschüsse,
//! lokale Befehle wie `/usage`), ist kein Gespräch und zählt nicht. Eine neue Frage ist
//! ein `user`-Eintrag bzw. eine jüngere Meldung des Hooks: dann arbeitet er wieder.

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::field::{number, text};
use crate::isotime::parse_iso;
use crate::prompt_cache::WORKING;
use crate::slot_state::SlotState;

/// Feld der Zustandsdatei: Art des API-Fehlers, mit dem die letzte Antwort endete.
pub const STOP_ERROR: &str = "stop_error";

/// Fehlerart eines erreichten Limits (`error` im Transcript und im Hook).
pub const RATE_LIMIT: &str = "rate_limit";

/// So viel vom Ende des Transcripts wird gelesen. Nach der Fehlermeldung schreibt Claude
/// nur noch kleine Einträge; die großen (Protokoll der Anfrage) stehen davor.
pub const TAIL_BYTES: u64 = 256 * 1024;
/// Meist steht der letzte Eintrag des Gesprächs schon hier; nur sonst wird mehr gelesen.
const SHORT_TAIL_BYTES: u64 = 24 * 1024;

/// Eine Antwort, die mit einem API-Fehler endete.
#[derive(Debug, Clone, PartialEq)]
pub struct ApiStop {
    /// Zeit des Eintrags (Unix-Sekunden).
    pub at: f64,
    /// `rate_limit`, `server_error` …; `unknown`, wenn der Eintrag keine Art nennt.
    pub error: String,
}

fn local_command(rec: &Value) -> bool {
    if rec.get("isMeta").and_then(Value::as_bool) == Some(true) {
        return true;
    }
    let content = rec.get("message").and_then(|m| m.get("content"));
    text(content).is_some_and(|c| c.starts_with("<command-name>") || c.starts_with("<local-command-"))
}

/// Endet dieses Stück Transcript (JSON-Zeilen) mit einem API-Fehler? Maßgeblich ist der
/// letzte Eintrag des Gesprächs im Hauptverlauf; kaputte Zeilen (auch eine halb
/// geschriebene letzte) und Unteragenten zählen nicht.
pub fn last_stop(chunk: &str) -> Option<ApiStop> {
    decided(chunk).flatten()
}

/// Wie [`last_stop`]; `None`, wenn in diesem Stück kein Eintrag des Gesprächs steht.
fn decided(chunk: &str) -> Option<Option<ApiStop>> {
    for rec in chunk.lines().rev().filter_map(|l| serde_json::from_str::<Value>(l).ok()) {
        if rec.get("isSidechain").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        match rec.get("type").and_then(Value::as_str) {
            Some("assistant") => {
                if rec.get("isApiErrorMessage").and_then(Value::as_bool) != Some(true) {
                    return Some(None);
                }
                let at = text(rec.get("timestamp")).and_then(parse_iso);
                return Some(at.map(|at| ApiStop { at, error: text(rec.get("error")).unwrap_or("unknown").to_string() }));
            }
            Some("user") if !local_command(&rec) => return Some(None),
            _ => {}
        }
    }
    None
}

/// Meldung eines Hintergrundauftrags (`origin.kind`), etwa eines Unteragenten, der selbst
/// am Limit scheiterte. Kommt sie nach dem Limit, schickt Claude Code sie nicht mehr ab.
fn task_notification(rec: &Value) -> bool {
    text(rec.get("origin").and_then(|o| o.get("kind"))) == Some("task-notification")
}

/// Hinweis, den Claude Code ins Transcript schreibt, wenn es nach einem Limit später selbst
/// weitermachen will („… set to continue automatically at …“).
const LIMIT_NOTICE: &str = "Usage limit reached";

/// Endete das Gespräch an einem Limit? Wie [`last_stop`] mit `rate_limit`, dazu der Fall,
/// dass Claude die Antwort im Kulanzrest selbst abschloss und nur den Hinweis schrieb.
/// Das angekündigte Weitermachen gehört dem laufenden Prozess; ein Umzug beendet ihn.
/// Meldungen von Hintergrundaufträgen danach ändern daran nichts, sie bleiben unbeantwortet.
pub fn ended_at_limit(chunk: &str) -> bool {
    for rec in chunk.lines().rev().filter_map(|l| serde_json::from_str::<Value>(l).ok()) {
        if rec.get("isSidechain").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        match rec.get("type").and_then(Value::as_str) {
            Some("system") if text(rec.get("content")).is_some_and(|c| c.starts_with(LIMIT_NOTICE)) => return true,
            Some("assistant") => {
                return rec.get("isApiErrorMessage").and_then(Value::as_bool) == Some(true) && text(rec.get("error")) == Some(RATE_LIMIT);
            }
            Some("user") if !local_command(&rec) && !task_notification(&rec) => return false,
            _ => {}
        }
    }
    false
}

/// Endete der Hauptverlauf am Limit eines einzelnen Modells („You've hit your <Modell> limit“)?
/// Dann der Modellname aus dem Text; 5 Stunden und Woche zählen nicht, die sind keine Modelle.
pub fn model_limit_hit(chunk: &str) -> Option<String> {
    for rec in chunk.lines().rev().filter_map(|l| serde_json::from_str::<Value>(l).ok()) {
        if rec.get("isSidechain").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        match rec.get("type").and_then(Value::as_str) {
            Some("assistant") => {
                if rec.get("isApiErrorMessage").and_then(Value::as_bool) != Some(true) || text(rec.get("error")) != Some(RATE_LIMIT) {
                    return None;
                }
                return message_text(&rec).and_then(|t| limit_name(&t));
            }
            Some("user") if !local_command(&rec) && !task_notification(&rec) => return None,
            _ => {}
        }
    }
    None
}

fn message_text(rec: &Value) -> Option<String> {
    let content = rec.get("message")?.get("content")?;
    if let Some(t) = content.as_str() {
        return Some(t.to_string());
    }
    Some(content.as_array()?.iter().filter_map(|c| text(c.get("text"))).collect::<Vec<_>>().join(" "))
}

fn limit_name(t: &str) -> Option<String> {
    const HEAD: &str = "hit your ";
    let lower = t.to_lowercase();
    let start = lower.find(HEAD)? + HEAD.len();
    let len = lower[start..].find(" limit")?;
    let name = t.get(start..start + len)?.trim();
    let general = ["5-hour", "weekly", "session", "usage", ""].contains(&name.to_lowercase().as_str());
    (!general && name.len() <= 40).then(|| name.to_string())
}

/// Ist die Antwort im Hauptverlauf zu Ende? Meldet der Agent trotzdem Arbeit, kommt sie von
/// einem Unteragenten: dessen Hooks schreiben in dieselbe Zustandsdatei.
pub fn main_turn_over(chunk: &str) -> bool {
    for rec in chunk.lines().rev().filter_map(|l| serde_json::from_str::<Value>(l).ok()) {
        if rec.get("isSidechain").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        match rec.get("type").and_then(Value::as_str) {
            Some("assistant") => {
                let reason = text(rec.get("message").and_then(|m| m.get("stop_reason")));
                return rec.get("isApiErrorMessage").and_then(Value::as_bool) == Some(true) || reason == Some("end_turn");
            }
            Some("user") if !local_command(&rec) => return false,
            _ => {}
        }
    }
    false
}

/// Ist die Antwort eines Agenten zu Ende, der `status` um `reported` gemeldet hat? Nur
/// wenn er Arbeit meldet und seit dem Fehler kein Hook mehr kam: eine jüngere Meldung
/// heißt, er arbeitet wieder (neue Frage, Unteragent).
pub fn turn_ended(status: &str, reported: f64, stop: &ApiStop) -> bool {
    WORKING.contains(&status) && stop.at >= reported
}

/// Das Ende einer Datei als Text, höchstens `max` Bytes; die erste, angeschnittene Zeile
/// fällt weg. `None`, wenn sie sich nicht lesen lässt.
pub fn read_tail(path: &Path, max: u64) -> Option<String> {
    let mut f = File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let start = len.saturating_sub(max);
    let mut buf = Vec::new();
    f.seek(SeekFrom::Start(start)).ok()?;
    f.take(len - start).read_to_end(&mut buf).ok()?;
    let from = if start > 0 { buf.iter().position(|b| *b == b'\n').map_or(buf.len(), |i| i + 1) } else { 0 };
    Some(String::from_utf8_lossy(&buf[from..]).into_owned())
}

#[derive(Debug)]
struct Seen {
    path: PathBuf,
    /// Länge der Datei beim letzten Lesen: gelesen wird nur, wenn sie sich ändert.
    len: Option<u64>,
    stop: Option<ApiStop>,
    /// Für diesen Fehler steht die Zeile schon im Protokoll.
    told: Option<f64>,
}

/// Beobachtet die Transcripts der Slots, die Arbeit melden.
#[derive(Debug, Default)]
pub struct ApiStopWatch {
    slots: HashMap<String, Seen>,
}

impl ApiStopWatch {
    /// Für jeden Slot, der Arbeit meldet, nachsehen, ob seine Antwort im Transcript mit
    /// einem API-Fehler endete; dann gilt er als `done` mit `stop_error`, nur in `states`.
    /// Ohne `transcript` in der Meldung bleibt alles, wie es ist. Rückgabe: Slot und
    /// Fehlerart derer, die eben erst erkannt wurden.
    pub fn settle(&mut self, states: &mut HashMap<String, SlotState>) -> Vec<(String, String)> {
        self.slots.retain(|slot, _| states.get(slot).is_some_and(is_working));
        let mut fresh = Vec::new();
        for (slot, st) in states.iter_mut().filter(|(_, st)| is_working(st)) {
            let (Some(reported), Some(path)) = (number(st.get("ts")), text(st.get("transcript")).map(PathBuf::from)) else {
                self.slots.remove(slot);
                continue;
            };
            let seen = self.slots.entry(slot.clone()).or_insert_with(|| Seen { path: path.clone(), len: None, stop: None, told: None });
            let len = std::fs::metadata(&path).ok().map(|m| m.len());
            if seen.path != path || seen.len != len || len.is_none() {
                let look = |max| read_tail(&path, max).and_then(|t| decided(&t));
                seen.stop = len.and_then(|_| look(SHORT_TAIL_BYTES).or_else(|| look(TAIL_BYTES))).flatten();
                seen.len = len;
                seen.path = path;
            }
            let Some(stop) = seen.stop.as_ref().filter(|s| turn_ended(status_of(st), reported, s)) else { continue };
            if seen.told != Some(stop.at) {
                seen.told = Some(stop.at);
                fresh.push((slot.clone(), stop.error.clone()));
            }
            st.insert(STOP_ERROR.into(), stop.error.clone().into());
            st.insert("status".into(), "done".into());
        }
        fresh.sort();
        fresh
    }
}

fn status_of(st: &SlotState) -> &str {
    st.get("status").and_then(Value::as_str).unwrap_or("")
}

fn is_working(st: &SlotState) -> bool {
    WORKING.contains(&status_of(st))
}
