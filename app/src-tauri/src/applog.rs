//! Protokolldatei der App: `%LOCALAPPDATA%\claude-agent-deck\agent-deck.log`.
//!
//! Eine Zeile je Ereignis mit Zeitstempel in UTC. Über [`MAX_BYTES`] geht die Datei nach `.1`,
//! auch mitten im Lauf: das Deck läuft oft tagelang.
//! Eigener Name statt `panel.log` der Python-Fassung, damit ein altes Log nicht mit
//! dem neuen verwechselt wird.
//!
//! Schreiben ist best effort: ein Log, das nicht schreiben kann, darf nichts kippen.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

pub const LOG_FILE: &str = "agent-deck.log";
const MAX_BYTES: u64 = 512 * 1024;

static SINK: OnceLock<Mutex<Sink>> = OnceLock::new();

struct Sink {
    path: PathBuf,
    file: Option<File>,
    bytes: u64,
}

impl Sink {
    fn open(path: PathBuf) -> Sink {
        let mut s = Sink { path, file: None, bytes: 0 };
        s.reopen();
        s
    }

    fn reopen(&mut self) {
        self.file = OpenOptions::new().create(true).append(true).open(&self.path).ok();
        self.bytes = fs::metadata(&self.path).map_or(0, |m| m.len());
    }

    fn write(&mut self, line: &str) {
        if self.bytes >= MAX_BYTES {
            self.file = None;
            let _ = fs::rename(&self.path, self.path.with_file_name(format!("{LOG_FILE}.1")));
            self.reopen();
            // Ließ sie sich nicht verschieben, erst nach weiteren `MAX_BYTES` wieder versuchen.
            if self.bytes >= MAX_BYTES {
                self.bytes = 0;
            }
        }
        if let Some(f) = self.file.as_mut() {
            let _ = f.write_all(line.as_bytes());
            self.bytes += line.len() as u64;
        }
    }
}

/// Log öffnen (einmal je Prozess) und Panics mitschreiben.
pub fn install(dir: &Path) -> PathBuf {
    let path = dir.join(LOG_FILE);
    let _ = fs::create_dir_all(dir);
    let _ = SINK.set(Mutex::new(Sink::open(path.clone())));
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        note(format!("PANIC: {info}"));
        prev(info);
    }));
    path
}

/// Eine Zeile ins Log (und im Entwicklungsbuild auf stderr).
pub fn note(msg: impl AsRef<str>) {
    let line = format!("[{}] {}\n", stamp(SystemTime::now()), msg.as_ref());
    if cfg!(debug_assertions) {
        eprint!("{line}");
    }
    if let Some(m) = SINK.get()
        && let Ok(mut s) = m.lock()
    {
        s.write(&line);
    }
}

/// Wann diese Exe gebaut wurde: die Versionsnummer allein unterscheidet die Stände nicht.
pub fn built() -> String {
    let exe = std::env::current_exe().and_then(fs::metadata).and_then(|m| m.modified());
    exe.map_or_else(|_| "unbekannt".into(), stamp)
}

/// Zeitstempel der Zeile in UTC (`2026-11-07 14:03:05Z`), gerechnet in `deck_core::isotime`.
fn stamp(t: SystemTime) -> String {
    deck_core::isotime::utc_stamp(t.duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_log_moves_aside_in_the_middle_of_a_run() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join(LOG_FILE);
        fs::write(&path, vec![b'x'; MAX_BYTES as usize - 1]).unwrap();
        let mut s = Sink::open(path.clone());
        s.write("noch hinein\n");
        s.write("neue Datei\n");
        assert_eq!(fs::read_to_string(&path).unwrap(), "neue Datei\n");
        assert!(fs::read_to_string(d.path().join(format!("{LOG_FILE}.1"))).unwrap().ends_with("noch hinein\n"));
    }
}
