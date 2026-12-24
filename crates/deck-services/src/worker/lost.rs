//! Beim Start des Decks: Arbeiter fortsetzen, die ein Neustart des Rechners oder eine
//! Abmeldung mitten in der Arbeit beendet hat.

use std::io;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};

use deck_core::worker::record::{Phase, WorkerRecord};

use super::files::all_records;
use super::places::Places;
use super::real::CREATE_NO_WINDOW;
use crate::guard;

/// Gibt es etwas fortzusetzen? Sonst startet beim Hochfahren kein Prozess dafür.
fn any(records: &[WorkerRecord]) -> bool {
    records.iter().any(|r| !r.phase.is_final() || (r.phase == Phase::Failed && r.lost))
}

/// `deck-worker resume --lost` neben der App aufrufen und darauf warten; `None` = nichts zu
/// tun, sonst ob alle fortgesetzt sind.
pub fn resume_after_start(bin: &Path) -> io::Result<Option<bool>> {
    if !any(&all_records(&Places::system())) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_unfinished_or_lost_workers_are_worth_a_process() {
        let rec = |phase, lost| WorkerRecord { name: "w".into(), phase, lost, ..WorkerRecord::default() };
        assert!(!any(&[rec(Phase::Done, false), rec(Phase::Failed, false), rec(Phase::Stopped, false)]));
        assert!(any(&[rec(Phase::Running, false)]) && any(&[rec(Phase::Waiting, false)]) && any(&[rec(Phase::Failed, true)]));
    }
}
