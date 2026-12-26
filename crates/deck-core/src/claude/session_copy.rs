//! Eine Session für den Umzug auf ein anderes Konto kopieren, ohne Claude Codes Rückfrage.
//!
//! Setzt claude eine Session fort, deren `session-owner` ein anderes Konto nennt, fragt es
//! „This session belongs to another account“. Mit „Copy … and continue“ bekommt die Kopie
//! einen `custom-title` „… (Branch)“, und der steht oben rechts im Eingabefeld (Claude
//! Code 2.1.340). Gehören beide Konten zur selben Organisation, legt das Deck die Kopie
//! selbst an, mit dem Zielkonto als Besitzer: dann fragt claude nicht und setzt keinen
//! Titel. Zwischen Organisationen bleibt die Frage bei claude, denn der Verlauf wäre dann
//! für die Admins einer anderen Organisation lesbar.

use std::fs;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::paths::{atomic_write_with, load_json};

/// Konto und Organisation, wie Claude Code sie in `session-owner` und `oauthAccount` führt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Owner {
    pub account: String,
    pub org: String,
}

const OWNER_MARK: &[u8] = b"\"type\":\"session-owner\"";

/// Das angemeldete Konto aus einer `.claude.json`.
pub fn owner_of_config(claude_json: &Value) -> Option<Owner> {
    owner_from(claude_json.get("oauthAccount")?)
}

/// Der Besitzer laut Transcript: der letzte `session-owner`-Eintrag.
pub fn last_owner(transcript: &[u8]) -> Option<Owner> {
    transcript
        .split(|b| *b == b'\n')
        .rev()
        .filter(|line| contains(line, OWNER_MARK))
        .find_map(|line| owner_from(&serde_json::from_slice::<Value>(line).ok()?))
}

fn owner_from(v: &Value) -> Option<Owner> {
    let field = |k: &str| v.get(k).and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_owned);
    Some(Owner { account: field("accountUuid")?, org: field("organizationUuid")? })
}

/// Kopiert das Deck selbst? Nur bei anderem Konto in derselben Organisation.
pub fn needs_copy(current: Option<&Owner>, target: &Owner) -> bool {
    current.is_some_and(|c| c.org == target.org && c.account != target.account)
}

/// Das Transcript als Session `new_sid` im Besitz von `target`. Titel, die Claude Code beim
/// Abzweigen selbst vergab („… (Branch)“), fallen weg; ein Name aus `/rename` bleibt.
pub fn copied(transcript: &[u8], old_sid: &str, new_sid: &str, target: &Owner) -> Vec<u8> {
    let from = format!("\"sessionId\":\"{old_sid}\"");
    let to = format!("\"sessionId\":\"{new_sid}\"");
    let mut out = Vec::with_capacity(transcript.len() + 4096);
    let mut first = true;
    for line in transcript.split(|b| *b == b'\n') {
        let line = if contains(line, OWNER_MARK) {
            match owned_by(line, old_sid, new_sid, target) {
                Some(rewritten) => rewritten,
                None => replace(line, from.as_bytes(), to.as_bytes()),
            }
        } else if is_branch_title(line) {
            continue;
        } else {
            replace(line, from.as_bytes(), to.as_bytes())
        };
        if !first {
            out.push(b'\n');
        }
        out.extend_from_slice(&line);
        first = false;
    }
    out
}

fn owned_by(line: &[u8], old_sid: &str, new_sid: &str, target: &Owner) -> Option<Vec<u8>> {
    let mut v: Value = serde_json::from_slice(line).ok()?;
    let o = v.as_object_mut()?;
    o.insert("accountUuid".into(), target.account.clone().into());
    o.insert("organizationUuid".into(), target.org.clone().into());
    if o.get("sessionId").and_then(Value::as_str) == Some(old_sid) {
        o.insert("sessionId".into(), new_sid.into());
    }
    serde_json::to_vec(&v).ok()
}

/// Eine `custom-title`- oder `agent-name`-Zeile mit einem Namen, den Claude Code beim
/// Abzweigen selbst vergibt.
fn is_branch_title(line: &[u8]) -> bool {
    if !contains(line, b"\"custom-title\"") && !contains(line, b"\"agent-name\"") {
        return false;
    }
    let Ok(v) = serde_json::from_slice::<Value>(line) else { return false };
    let name = match v.get("type").and_then(Value::as_str) {
        Some("custom-title") => v.get("customTitle"),
        Some("agent-name") => v.get("agentName"),
        _ => None,
    };
    name.and_then(Value::as_str).is_some_and(is_branch_name)
}

/// „Titel (Branch)“ oder „Titel (Branch 2)“.
pub(crate) fn is_branch_name(name: &str) -> bool {
    let Some(rest) = name.strip_suffix(')') else { return false };
    let Some(at) = rest.rfind("(Branch") else { return false };
    let number = &rest[at + "(Branch".len()..];
    number.is_empty() || number.strip_prefix(' ').is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

fn replace(hay: &[u8], from: &[u8], to: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(hay.len());
    let mut i = 0;
    while i < hay.len() {
        if hay[i..].starts_with(from) {
            out.extend_from_slice(to);
            i += from.len();
        } else {
            out.push(hay[i]);
            i += 1;
        }
    }
    out
}

/// Eine angelegte Kopie: neue Session-Id und wie es dem Begleitordner erging.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionCopy {
    pub session_id: String,
    pub companion: TreeCopy,
}

/// Ergebnis einer Ordnerkopie: kopierte Dateien und Einträge, die nicht gingen.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TreeCopy {
    pub files: usize,
    pub failed: usize,
}

/// Legt neben `transcript` eine Kopie `new_sid` im Besitz des Kontos aus `claude_json` an,
/// samt Begleitordner. `None` = nicht nötig (schon sein Besitz, andere Organisation, Besitzer
/// unbekannt): dann wird die Session selbst fortgesetzt, mit ihrem eigenen Ordner.
///
/// Im Begleitordner `<id>` liegen die Verläufe der Unteragenten und große Werkzeugausgaben.
/// Ohne ihn unter der neuen Id findet SendMessage an einen unterbrochenen Unteragenten nach
/// dem Fortsetzen „No transcript found for agent ID“.
pub fn copy_beside(transcript: &Path, session_id: &str, claude_json: &Path, new_sid: String) -> io::Result<Option<SessionCopy>> {
    let Some(target) = load_json(claude_json).as_ref().and_then(owner_of_config) else { return Ok(None) };
    let bytes = fs::read(transcript)?;
    if !needs_copy(last_owner(&bytes).as_ref(), &target) {
        return Ok(None);
    }
    let dest = transcript.with_file_name(format!("{new_sid}.jsonl"));
    atomic_write_with(&dest, &copied(&bytes, session_id, &new_sid, &target), ".deck-copy")?;
    let companion = copy_tree(&transcript.with_file_name(session_id), &transcript.with_file_name(&new_sid));
    Ok(Some(SessionCopy { session_id: new_sid, companion }))
}

/// Kopiert `from` rekursiv nach `to`. Verknüpfungen (Symlink, Junction) werden übersprungen,
/// nie verfolgt; ein Fehler bei einem Eintrag bricht den Rest nicht ab. Fehlt `from`, gibt
/// es nichts zu tun.
pub fn copy_tree(from: &Path, to: &Path) -> TreeCopy {
    let mut out = TreeCopy::default();
    if fs::symlink_metadata(from).is_ok_and(|m| m.is_dir()) {
        copy_dir(from, to, &mut out);
    }
    out
}

fn copy_dir(from: &Path, to: &Path, out: &mut TreeCopy) {
    let entries = match fs::create_dir_all(to).and_then(|()| fs::read_dir(from)) {
        Ok(e) => e,
        Err(_) => {
            out.failed += 1;
            return;
        }
    };
    for entry in entries {
        let Ok(entry) = entry else {
            out.failed += 1;
            continue;
        };
        let Ok(kind) = entry.file_type() else {
            out.failed += 1;
            continue;
        };
        let dest = to.join(entry.file_name());
        if kind.is_symlink() {
            continue;
        }
        if kind.is_dir() {
            copy_dir(&entry.path(), &dest, out);
        } else if fs::copy(entry.path(), &dest).is_ok() {
            out.files += 1;
        } else {
            out.failed += 1;
        }
    }
}

#[cfg(test)]
#[path = "session_copy_tests.rs"]
mod tests;
