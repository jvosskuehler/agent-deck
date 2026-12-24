//! Schreibt den Titel des Decks an geschlossene Chats, damit `/resume` ihn zeigt
//! (Regeln: `deck_core::claude::resume_title`). Eigener Thread, alle [`EVERY`].
//!
//! Gelesen wird ein Transcript nur, wenn sich seit dem letzten Blick seine Größe oder der
//! Cache der Session geändert hat; ein laufender Chat wird übersprungen und beim nächsten
//! Durchgang wieder angesehen.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use deck_core::claude::resume_title::{TAIL_BYTES, line_to_append, running_session};
use deck_core::claude::summary_cache::{read_cache, transcript_path};
use serde_json::Value;

pub const EVERY: Duration = Duration::from_secs(30);
/// Ältere Caches gehören zu Chats, die keiner mehr fortsetzt (wie `summary` beim Aufräumen).
const KEEP: Duration = Duration::from_secs(14 * 86_400);

pub type Log = Arc<dyn Fn(String) + Send + Sync>;

/// Stand beim letzten Blick: Änderungszeit des Caches, Größe des Transcripts.
type Seen = (SystemTime, u64);

pub struct ResumeTitles {
    summaries: PathBuf,
    projects: PathBuf,
    sessions: PathBuf,
    seen: HashMap<String, Seen>,
    transcripts: HashMap<String, PathBuf>,
    failed: u32,
}

impl ResumeTitles {
    pub fn new(summaries: PathBuf, projects: PathBuf, sessions: PathBuf) -> ResumeTitles {
        ResumeTitles { summaries, projects, sessions, seen: HashMap::new(), transcripts: HashMap::new(), failed: 0 }
    }

    /// Ein Durchgang; gibt die Sessions zurück, deren Transcript einen Titel bekam.
    pub fn pass(&mut self, now: SystemTime, log: &dyn Fn(String)) -> Vec<String> {
        let Ok(rd) = fs::read_dir(&self.summaries) else { return Vec::new() };
        let running = self.running();
        let mut written = Vec::new();
        let mut errors = 0;
        for e in rd.flatten() {
            let path = e.path();
            let Some(sid) = session_of(&path) else { continue };
            let Some(cache_time) = e.metadata().and_then(|m| m.modified()).ok() else { continue };
            if now.duration_since(cache_time).is_ok_and(|age| age > KEEP) || running.contains(&sid) {
                continue;
            }
            let Some((transcript, size)) = self.transcript(&sid) else { continue };
            if self.seen.get(&sid) == Some(&(cache_time, size)) {
                continue;
            }
            match self.sync(&sid, &transcript) {
                Ok(Some(new_size)) => {
                    written.push(sid.clone());
                    self.seen.insert(sid, (cache_time, new_size));
                }
                Ok(None) => {
                    self.seen.insert(sid, (cache_time, size));
                }
                Err(_) => errors += 1,
            }
        }
        if errors > 0 && self.failed == 0 {
            log(format!("Resume-Titel: {errors} Transcripts nicht beschreibbar, nächster Versuch in {} s", EVERY.as_secs()));
        } else if errors == 0 && self.failed > 0 {
            log("Resume-Titel: Transcripts wieder beschreibbar".into());
        }
        self.failed = errors;
        written
    }

    /// Titel anhängen, wenn nötig; `Some(neue Größe)`, wenn geschrieben wurde.
    fn sync(&self, sid: &str, transcript: &Path) -> std::io::Result<Option<u64>> {
        let Some(title) = read_cache(&self.summaries, sid).and_then(|c| c.get("title").and_then(Value::as_str).map(str::to_owned)) else {
            return Ok(None);
        };
        let Some(line) = line_to_append(&read_tail(transcript)?, sid, &title) else { return Ok(None) };
        let mut f = fs::OpenOptions::new().append(true).open(transcript)?;
        f.write_all(line.as_bytes())?;
        Ok(Some(f.metadata()?.len()))
    }

    /// Das Transcript einer Session und seine Größe.
    fn transcript(&mut self, sid: &str) -> Option<(PathBuf, u64)> {
        let size = |p: &Path| fs::metadata(p).ok().filter(|m| m.is_file()).map(|m| m.len());
        if let Some((p, n)) = self.transcripts.get(sid).and_then(|p| Some((p, size(p)?))) {
            return Some((p.clone(), n));
        }
        let p = transcript_path(&self.projects, sid, None)?;
        let n = size(&p)?;
        self.transcripts.insert(sid.to_owned(), p.clone());
        Some((p, n))
    }

    fn running(&self) -> HashSet<String> {
        let Ok(rd) = fs::read_dir(&self.sessions) else { return HashSet::new() };
        rd.flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
            .filter_map(|e| running_session(&fs::read(e.path()).ok()?))
            .collect()
    }
}

/// `<session-id>.json` im Cache-Ordner; Nebendateien (`areas.json`, `….sent.json`) nicht.
fn session_of(path: &Path) -> Option<String> {
    let name = path.file_name()?.to_str()?;
    let sid = name.strip_suffix(".json")?;
    (sid.len() == 36 && sid.chars().all(|c| c.is_ascii_hexdigit() || c == '-')).then(|| sid.to_owned())
}

fn read_tail(path: &Path) -> std::io::Result<Vec<u8>> {
    let mut f = fs::File::open(path)?;
    let len = f.metadata()?.len();
    f.seek(SeekFrom::Start(len.saturating_sub(TAIL_BYTES)))?;
    let mut buf = Vec::new();
    f.read_to_end(&mut buf)?;
    Ok(buf)
}

/// Den Thread starten (die App, nur für Agenten unter Windows).
pub fn start(mut titles: ResumeTitles, log: Log) {
    let thread_log = log.clone();
    let spawned = std::thread::Builder::new().name("resume-title".into()).spawn(move || {
        loop {
            titles.pass(SystemTime::now(), thread_log.as_ref());
            std::thread::sleep(EVERY);
        }
    });
    if let Err(e) = spawned {
        log(format!("Resume-Titel: Thread startet nicht: {e}"));
    }
}

#[cfg(test)]
#[path = "resume_title_tests.rs"]
mod tests;
