//! Die Kopie einer Session für den Kontoumzug auf die Platte legen (Regeln und Dateiarbeit:
//! `deck_core::claude::session_copy`).

use std::io;
use std::path::Path;

use deck_core::claude::session_copy::{SessionCopy, copy_beside};

/// [`copy_beside`] mit einer neuen Id.
pub fn copy_for_account(transcript: &Path, session_id: &str, claude_json: &Path) -> io::Result<Option<SessionCopy>> {
    crate::guard::check("Session für den Kontoumzug kopieren")?;
    copy_beside(transcript, session_id, claude_json, uuid::Uuid::new_v4().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_real_copy_is_locked_in_tests() {
        let d = tempfile::tempdir().unwrap();
        assert!(copy_for_account(&d.path().join("s.jsonl"), "s", &d.path().join(".claude.json")).is_err());
    }
}
