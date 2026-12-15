//! „Letzte Sessions“ im Menü der ＋-Karte: die zuletzt benutzten Claude-Sessions aus Claudes
//! eigenen Transcripts (`projects/<Ordner>/<Session>.jsonl`), auch solche, die nicht im Deck
//! liefen. Fortgesetzt wird mit `claude --resume <id>` im Ordner der Session.
//!
//! Gelesen wird nur Kopf und Ende jeder Datei ([`HEAD_BYTES`], [`TAIL_BYTES`]): Transcripts
//! werden mehrere MB groß, und das Menü baut sich beim Rechtsklick auf, in WSL über
//! `\\wsl.localhost`. `cwd` steht an der ersten Nachricht, der Titel wird laufend neu
//! geschrieben und steht darum fast immer im Ende.

use std::collections::HashSet;
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde_json::Value;

use crate::agent_flags::valid_session;
use crate::paths::load_json;
use crate::text::{char_len, squash_ws, take_chars};

/// So viele Sessions zeigt das Menü.
pub const RECENT_MAX: usize = 10;
pub const HEAD_BYTES: u64 = 64 * 1024;
pub const TAIL_BYTES: u64 = 64 * 1024;
/// Höchstens so viele Dateien werden gelesen, auch wenn viele leer sind: das Menü wartet.
const SCAN_MAX: usize = 4 * RECENT_MAX;
/// Länge des Titels im Menü (Zeichen).
const TITLE_MAX: usize = 58;

/// Eine Session, die das Menü anbietet.
#[derive(Debug, Clone, PartialEq)]
pub struct RecentSession {
    pub id: String,
    /// Arbeitsordner, wie Claude ihn meldet (in WSL ein Linux-Pfad).
    pub cwd: String,
    pub title: String,
    /// Letzte Änderung des Transcripts (Unix-Sekunden).
    pub ts: f64,
}

/// Was Kopf und Ende eines Transcripts über die Session sagen.
#[derive(Debug, Clone, PartialEq)]
pub struct Meta {
    pub cwd: String,
    pub title: String,
}

/// Ordner und Titel aus Kopf und Ende eines Transcripts. Titel in dieser Reihenfolge:
/// `/rename` (`custom-title`), der Titel des Decks (`deck_title`, aus dem Summary-Cache),
/// Claudes eigener (`ai-title`), sonst die erste getippte Nachricht. `None`, wenn kein
/// Ordner dasteht (`--resume` fände die Session nicht) oder nie etwas getippt wurde.
/// Eine vom Lesefenster angeschnittene Zeile wird übersprungen.
pub fn read_meta(head: &str, tail: &str, deck_title: Option<&str>) -> Option<Meta> {
    let parse = |s: &str| s.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()).collect::<Vec<_>>();
    let (head, tail) = (parse(head), parse(tail));
    let all = || head.iter().chain(tail.iter());
    let cwd = all().find_map(|v| str_of(v, "cwd"))?;
    let last = |kind: &str, key: &str| all().filter(|v| str_of(v, "type").as_deref() == Some(kind)).filter_map(|v| str_of(v, key)).next_back();
    let typed = head.iter().find_map(typed_prompt);
    let title = last("custom-title", "customTitle")
        .or_else(|| deck_title.map(str::trim).filter(|t| !t.is_empty()).map(String::from))
        .or_else(|| last("ai-title", "aiTitle"))
        .or(typed)?;
    Some(Meta { cwd, title: squash_ws(&title) })
}

fn str_of(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(String::from)
}

/// Text einer getippten Nachricht. Werkzeug-Ergebnisse, Hook-Ausgaben und Befehlszeilen
/// (`<command-name>`, `<local-command-caveat>` …) sind keine.
fn typed_prompt(v: &Value) -> Option<String> {
    if str_of(v, "type").as_deref() != Some("user") || v.get("isSidechain").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    let content = v.get("message")?.get("content")?;
    let text = match content {
        Value::String(s) => s.clone(),
        Value::Array(parts) => {
            parts.iter().filter(|p| str_of(p, "type").as_deref() == Some("text")).filter_map(|p| str_of(p, "text")).collect::<Vec<_>>().join(" ")
        }
        _ => return None,
    };
    let text = squash_ws(&text);
    (!text.is_empty() && !text.starts_with('<')).then_some(text)
}

/// Eintrag im Menü: „Titel · Ordner“, der Titel gekürzt. `&` verdoppelt: im Windows-Menü
/// wäre es sonst ein Tastenkürzel und verschwände.
pub fn label(s: &RecentSession) -> String {
    let title = if char_len(&s.title) > TITLE_MAX { format!("{}…", take_chars(&s.title, TITLE_MAX - 1)) } else { s.title.clone() };
    let folder = crate::start_folders::folder_name(&s.cwd);
    format!("{title} · {folder}").replace('&', "&&")
}

/// Die neuesten Sessions unter `projects`, höchstens `limit`, ohne die in `open` (sie
/// haben schon eine Kachel). Titel des Decks kommen aus `summaries` (`<id>.json`, `title`).
/// Ein fehlender Ordner ergibt eine leere Liste.
pub fn recent(projects: &Path, summaries: &Path, open: &HashSet<String>, limit: usize) -> Vec<RecentSession> {
    let mut files: Vec<(f64, String, PathBuf)> = transcripts(projects)
        .into_iter()
        .filter(|(id, _)| valid_session(id) && !open.contains(id))
        .filter_map(|(id, p)| Some((mtime(&p)?, id, p)))
        .collect();
    files.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut out = Vec::new();
    for (ts, id, path) in files.into_iter().take(SCAN_MAX) {
        if out.len() >= limit {
            break;
        }
        let deck_title = load_json(&summaries.join(format!("{id}.json"))).and_then(|v| str_of(&v, "title"));
        let Some((head, tail)) = head_and_tail(&path) else { continue };
        if let Some(m) = read_meta(&head, &tail, deck_title.as_deref()) {
            out.push(RecentSession { id, cwd: m.cwd, title: m.title, ts });
        }
    }
    out
}

/// `(Session-ID, Pfad)` jeder `.jsonl` eine Ebene unter den Projektordnern.
fn transcripts(projects: &Path) -> Vec<(String, PathBuf)> {
    let Ok(dirs) = fs::read_dir(projects) else { return Vec::new() };
    dirs.flatten()
        .filter(|d| d.path().is_dir())
        .filter_map(|d| fs::read_dir(d.path()).ok())
        .flat_map(|files| files.flatten().map(|f| f.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "jsonl") && p.is_file())
        .filter_map(|p| Some((p.file_stem()?.to_string_lossy().into_owned(), p)))
        .collect()
}

fn mtime(p: &Path) -> Option<f64> {
    let t = fs::metadata(p).and_then(|m| m.modified()).ok()?;
    Some(t.duration_since(UNIX_EPOCH).ok()?.as_secs_f64())
}

/// Die ersten [`HEAD_BYTES`] und die letzten [`TAIL_BYTES`] (bei kleinen Dateien nur der
/// Kopf). Kaputtes UTF-8 an den Schnittkanten wird ersetzt, nicht abgelehnt.
fn head_and_tail(p: &Path) -> Option<(String, String)> {
    let mut f = fs::File::open(p).ok()?;
    let len = f.metadata().ok()?.len();
    let mut head = Vec::new();
    (&mut f).take(HEAD_BYTES).read_to_end(&mut head).ok()?;
    let mut tail = Vec::new();
    if len > HEAD_BYTES {
        let start = len.saturating_sub(TAIL_BYTES).max(HEAD_BYTES);
        f.seek(SeekFrom::Start(start)).ok()?;
        f.take(len - start).read_to_end(&mut tail).ok()?;
    }
    Some((String::from_utf8_lossy(&head).into_owned(), String::from_utf8_lossy(&tail).into_owned()))
}
