//! Die Kopie einer Session für den Kontoumzug auf die Platte legen (Regeln:
//! `deck_core::claude::session_copy`).

use std::fs;
use std::io;
use std::path::Path;

use deck_core::claude::session_copy::{copied, last_owner, needs_copy, owner_of_config};
use deck_core::paths::{atomic_write_with, load_json};

/// Legt neben `transcript` eine Kopie im Besitz des Kontos aus `claude_json` an und gibt
/// ihre Session-Id zurück. `None` = nicht nötig (schon sein Besitz, andere Organisation,
/// Besitzer unbekannt): dann wird die Session selbst fortgesetzt.
pub fn copy_for_account(transcript: &Path, session_id: &str, claude_json: &Path) -> io::Result<Option<String>> {
    crate::guard::check("Session für den Kontoumzug kopieren")?;
    let Some(target) = load_json(claude_json).as_ref().and_then(owner_of_config) else { return Ok(None) };
    let bytes = fs::read(transcript)?;
    if !needs_copy(last_owner(&bytes).as_ref(), &target) {
        return Ok(None);
    }
    let new_sid = uuid::Uuid::new_v4().to_string();
    let dest = transcript.with_file_name(format!("{new_sid}.jsonl"));
    atomic_write_with(&dest, &copied(&bytes, session_id, &new_sid, &target), ".deck-copy")?;
    Ok(Some(new_sid))
}
