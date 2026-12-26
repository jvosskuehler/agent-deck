//! Verbrauch aus allen Transcripts dieses Servers für die Kostenansicht des Laptops, gekürzt
//! auf das, was sie braucht (`deck_core::costs::slim`). Der Stand liegt beim Laptop.

use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use deck_core::costs::KEEP_S;
use deck_core::costs::slim::slim;
use deck_core::remote::proto::CostPiece;

const EVERY: Duration = Duration::from_secs(30);
/// So viel höchstens je Nachricht: Zustände und Transcripts sollen dazwischen durchkommen.
const BATCH: usize = 256 * 1024;

pub struct Costs {
    root: PathBuf,
    /// Transcript → schon ausgewertete Bytes.
    seen: BTreeMap<String, u64>,
    /// Transcript → letzte Antwort darin.
    last: HashMap<String, String>,
}

/// Läuft, bis `send` nichts mehr annimmt.
pub fn watch(root: PathBuf, seen: BTreeMap<String, u64>, send: impl Fn(Vec<CostPiece>) -> bool + Send + 'static) {
    std::thread::spawn(move || {
        let mut c = Costs::new(root, seen);
        while c.pass(&send) {
            std::thread::sleep(EVERY);
        }
    });
}

fn transcripts(dir: &Path, since: SystemTime, out: &mut Vec<(PathBuf, u64)>) {
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        let (path, Ok(m)) = (e.path(), e.metadata()) else { continue };
        if m.is_dir() {
            transcripts(&path, since, out);
        } else if m.is_file() && path.extension().is_some_and(|x| x == "jsonl") && m.modified().is_ok_and(|t| t >= since) {
            out.push((path, m.len()));
        }
    }
}

impl Costs {
    pub fn new(root: PathBuf, seen: BTreeMap<String, u64>) -> Costs {
        Costs { root, seen, last: HashMap::new() }
    }

    /// Alles Neue einmal schicken. `false`: `send` nimmt nichts mehr an.
    pub fn pass(&mut self, send: &impl Fn(Vec<CostPiece>) -> bool) -> bool {
        let mut files = Vec::new();
        transcripts(&self.root, SystemTime::now() - Duration::from_secs_f64(KEEP_S), &mut files);
        let mut batch = Vec::new();
        let mut size = 0;
        for (file, len) in files {
            let Some(path) = file.strip_prefix(&self.root).ok().and_then(Path::to_str).map(String::from) else { continue };
            let mut at = self.seen.get(&path).copied().filter(|n| *n <= len).unwrap_or(0);
            if at == len {
                continue;
            }
            let Ok(mut input) = File::open(&file).and_then(|mut f| f.seek(SeekFrom::Start(at)).map(|_| BufReader::new(f))) else { continue };
            let last = self.last.entry(path.clone()).or_default();
            let (mut lines, mut buf, began) = (String::new(), Vec::new(), at);
            loop {
                buf.clear();
                // Eine Zeile ohne `\n` am Ende schreibt Claude Code gerade noch.
                if input.read_until(b'\n', &mut buf).is_err() || buf.last() != Some(&b'\n') {
                    break;
                }
                at += buf.len() as u64;
                if let Some(short) = std::str::from_utf8(&buf).ok().and_then(|l| slim(l.trim_end(), last)) {
                    size += short.len();
                    lines.push_str(&short);
                    lines.push('\n');
                }
                if size >= BATCH {
                    size = 0;
                    batch.push(CostPiece { path: path.clone(), to: at, lines: std::mem::take(&mut lines) });
                    if !send(std::mem::take(&mut batch)) {
                        return false;
                    }
                }
            }
            if at != began {
                self.seen.insert(path.clone(), at);
                batch.push(CostPiece { path, to: at, lines });
            }
        }
        batch.is_empty() || send(batch)
    }
}
