//! Die Kopie einer Session für den Kontoumzug auf die Platte legen (Regeln:
//! `deck_core::claude::session_copy`).
//!
//! Neben dem Transcript `<id>.jsonl` liegt der Begleitordner `<id>\` mit den Verläufen der
//! Unteragenten (`subagents\agent-<id>.jsonl`) und großen Werkzeugausgaben. Ohne ihn unter
//! der neuen Id findet SendMessage an einen unterbrochenen Unteragenten nach dem Fortsetzen
//! „No transcript found for agent ID“. Er wird unverändert mitkopiert.

use std::fs;
use std::io;
use std::path::Path;

use deck_core::claude::session_copy::{copied, last_owner, needs_copy, owner_of_config};
use deck_core::paths::{atomic_write_with, load_json};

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

/// Legt neben `transcript` eine Kopie im Besitz des Kontos aus `claude_json` an, samt
/// Begleitordner. `None` = nicht nötig (schon sein Besitz, andere Organisation, Besitzer
/// unbekannt): dann wird die Session selbst fortgesetzt, mit ihrem eigenen Ordner.
pub fn copy_for_account(transcript: &Path, session_id: &str, claude_json: &Path) -> io::Result<Option<SessionCopy>> {
    crate::guard::check("Session für den Kontoumzug kopieren")?;
    let Some(target) = load_json(claude_json).as_ref().and_then(owner_of_config) else { return Ok(None) };
    let bytes = fs::read(transcript)?;
    if !needs_copy(last_owner(&bytes).as_ref(), &target) {
        return Ok(None);
    }
    let new_sid = uuid::Uuid::new_v4().to_string();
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
mod tests {
    use super::*;

    #[test]
    fn the_companion_folder_is_copied_with_all_subfolders_unchanged() {
        let d = tempfile::tempdir().unwrap();
        let from = d.path().join("old");
        fs::create_dir_all(from.join("subagents")).unwrap();
        fs::create_dir_all(from.join("tool-results")).unwrap();
        fs::write(from.join("subagents").join("agent-a1.jsonl"), b"{\"sessionId\":\"old\"}\n").unwrap();
        fs::write(from.join("subagents").join("agent-a1.meta.json"), b"{}").unwrap();
        fs::write(from.join("tool-results").join("r.txt"), b"x").unwrap();
        let to = d.path().join("new");
        assert_eq!(copy_tree(&from, &to), TreeCopy { files: 3, failed: 0 });
        assert_eq!(fs::read(to.join("subagents").join("agent-a1.jsonl")).unwrap(), b"{\"sessionId\":\"old\"}\n");
        assert!(to.join("tool-results").join("r.txt").is_file());
        assert!(from.join("subagents").join("agent-a1.jsonl").is_file(), "das Original bleibt");
    }

    #[test]
    fn a_session_without_companion_folder_has_nothing_to_copy() {
        let d = tempfile::tempdir().unwrap();
        let to = d.path().join("new");
        assert_eq!(copy_tree(&d.path().join("fehlt"), &to), TreeCopy::default());
        assert!(!to.exists());
    }

    #[test]
    fn a_folder_link_inside_is_skipped_not_followed() {
        let d = tempfile::tempdir().unwrap();
        let outside = d.path().join("outside");
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("secret.txt"), b"x").unwrap();
        let from = d.path().join("old");
        fs::create_dir_all(&from).unwrap();
        fs::write(from.join("a.txt"), b"a").unwrap();
        #[cfg(windows)]
        let linked = std::os::windows::fs::symlink_dir(&outside, from.join("link")).is_ok();
        #[cfg(not(windows))]
        let linked = std::os::unix::fs::symlink(&outside, from.join("link")).is_ok();
        let to = d.path().join("new");
        assert_eq!(copy_tree(&from, &to).files, 1);
        if linked {
            assert!(!to.join("link").exists(), "die Verknüpfung wird weder kopiert noch verfolgt");
        }
    }

    #[test]
    fn the_real_copy_is_locked_in_tests() {
        let d = tempfile::tempdir().unwrap();
        assert!(copy_for_account(&d.path().join("s.jsonl"), "s", &d.path().join(".claude.json")).is_err());
    }
}
