//! Beim Start des Decks: Arbeiter fortsetzen, die ein Neustart des Rechners oder eine
//! Abmeldung mitten in der Arbeit beendet hat.

use std::io;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};

use super::files::anything_lost;
use super::places::Places;
use super::real::{CREATE_NO_WINDOW, alive};
use crate::guard;

/// `deck-worker resume --lost` neben der App aufrufen und darauf warten; `None` = nichts zu
/// tun, sonst ob alle fortgesetzt sind.
pub fn resume_after_start(bin: &Path) -> io::Result<Option<bool>> {
    if !anything_lost(&Places::system(), alive) {
        return Ok(None);
    }
    guard::check("Verlorene Arbeiter fortsetzen")?;
    // Keine Pipes: die losgelösten Aufseher erbten sie, und das Lesen endete nie.
    let status = Command::new(bin.join("deck-worker.exe"))
        .args(["resume", "--lost"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .status()?;
    Ok(Some(status.success()))
}
