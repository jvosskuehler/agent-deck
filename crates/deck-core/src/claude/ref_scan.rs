//! Ein Transcript fortlaufend auf Ticket, PR und worktree lesen: nur, was seit dem letzten
//! Blick dazukam. Das Transcript eines arbeitenden Agenten wächst alle paar Sekunden und
//! hat schnell 10 bis 30 MB; es jedes Mal ganz zu lesen und zu parsen kostete mehr als der
//! ganze übrige Takt.

use std::fs::File;
use std::io::{self, BufRead, BufReader, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::claude::refs::{RefTally, Refs};
use crate::claude::summarize::turn_of;
use crate::claude::worktree_use::{WorktreeTally, WorktreeUse};

/// Stand eines Transcripts zwischen zwei Blicken.
#[derive(Debug, Default)]
pub struct RefScan {
    seen: Option<Seen>,
}

#[derive(Debug)]
struct Seen {
    path: PathBuf,
    project: Option<String>,
    /// Bis hier ist gelesen (Byte, Ende einer Zeile).
    offset: u64,
    refs: RefTally,
    worktrees: WorktreeTally,
}

impl RefScan {
    /// `path` bis zum Ende nachlesen. Eine andere Datei, ein anderes Projekt oder eine
    /// geschrumpfte Datei beginnt von vorn.
    pub fn advance(&mut self, path: &Path, project: Option<&str>) -> io::Result<(Refs, Option<WorktreeUse>)> {
        let mut file = File::open(path)?;
        let len = file.metadata()?.len();
        let mut seen = self.seen.take().filter(|s| s.path == path && s.project.as_deref() == project && s.offset <= len).unwrap_or_else(|| Seen {
            path: path.to_path_buf(),
            project: project.map(String::from),
            offset: 0,
            refs: RefTally::new(project),
            worktrees: WorktreeTally::default(),
        });
        file.seek(SeekFrom::Start(seen.offset))?;
        let mut reader = BufReader::with_capacity(1 << 16, file);
        let mut line = Vec::new();
        loop {
            line.clear();
            let n = reader.read_until(b'\n', &mut line)?;
            if n == 0 {
                break;
            }
            let rec = serde_json::from_str::<Value>(String::from_utf8_lossy(&line).trim()).ok();
            // Eine Zeile ohne Ende schreibt Claude Code gerade noch: beim nächsten Mal ganz.
            if rec.is_none() && line.last() != Some(&b'\n') {
                break;
            }
            seen.offset += n as u64;
            if let Some(rec) = rec {
                seen.worktrees.add(&rec);
                if let Some(turn) = turn_of(&rec) {
                    seen.refs.add(&turn);
                }
            }
        }
        let out = (seen.refs.refs(), seen.worktrees.active());
        self.seen = Some(seen);
        Ok(out)
    }
}

#[cfg(test)]
#[path = "ref_scan_tests.rs"]
mod tests;
