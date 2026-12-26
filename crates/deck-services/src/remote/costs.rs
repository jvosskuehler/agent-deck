//! Verbrauch vom Server auf der Platte: gekürzte Transcript-Zeilen in einem Ordner, den der
//! Kostendienst liest wie jeden anderen (`crate::costs`), und wie weit der Server sie
//! schon ausgewertet hat.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use deck_core::costs::KEEP_S;
use deck_core::paths::{load_json, save_json};
use deck_core::remote::Remote;
use deck_core::remote::proto::CostPiece;

const SEEN: &str = "seen.json";

pub struct CostStore {
    remote: Remote,
    /// Transcript → (ausgewertete Bytes, wann zuletzt gemeldet).
    seen: BTreeMap<String, (u64, f64)>,
}

impl CostStore {
    pub fn open(remote: &Remote, now: f64) -> CostStore {
        let dir = PathBuf::from(remote.costs_dir());
        let mut seen: BTreeMap<String, (u64, f64)> = load_json(&dir.join(SEEN)).and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
        // Der Server sieht sich so alte Transcripts nicht mehr an.
        seen.retain(|_, (_, at)| now - *at < KEEP_S);
        drop_old(&dir, SystemTime::now() - Duration::from_secs_f64(KEEP_S));
        CostStore { remote: remote.clone(), seen }
    }

    pub fn seen(&self) -> BTreeMap<String, u64> {
        self.seen.iter().map(|(p, (to, _))| (p.clone(), *to)).collect()
    }

    /// Erst die Zeilen, dann der Stand: nach einem Abbruch dazwischen kommen sie noch einmal,
    /// und jede Antwort zählt ohnehin nur einmal.
    pub fn take(&mut self, pieces: Vec<CostPiece>, now: f64) -> io::Result<()> {
        for p in pieces {
            let Some(file) = self.remote.cost_file(&p.path).map(PathBuf::from) else { continue };
            if !p.lines.is_empty() {
                fs::create_dir_all(file.parent().unwrap_or(Path::new("")))?;
                fs::OpenOptions::new().create(true).append(true).open(&file)?.write_all(p.lines.as_bytes())?;
            }
            self.seen.insert(p.path, (p.to, now));
        }
        save_json(&Path::new(&self.remote.costs_dir()).join(SEEN), &serde_json::to_value(&self.seen).unwrap_or_default())
    }
}

fn drop_old(dir: &Path, before: SystemTime) {
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(m) = e.metadata() else { continue };
        if m.is_dir() {
            drop_old(&e.path(), before);
            // Nur leere Ordner lassen sich so entfernen.
            let _ = fs::remove_dir(e.path());
        } else if m.modified().is_ok_and(|t| t < before) {
            let _ = fs::remove_file(e.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use deck_core::remote::host::Host;

    use super::*;
    use crate::costs::CostScanner;

    fn piece(path: &str, to: u64, lines: &str) -> CostPiece {
        CostPiece { path: path.into(), to, lines: lines.into() }
    }

    fn answer(id: &str) -> String {
        format!("{}\n", serde_json::json!({"type": "assistant", "timestamp": "2026-11-16T09:00:00Z", "cwd": "/home/j/wt/4258-api", "message": {"id": id, "model": "claude-opus-5-6", "usage": {"input_tokens": 1000}}}))
    }

    #[test]
    fn reports_of_the_server_count_like_transcripts_here_and_never_twice() {
        let d = tempfile::tempdir().unwrap();
        let remote = Remote { host: Host::parse("box").unwrap(), home: "/home/j".into(), mirror: d.path().join("box").to_string_lossy().into_owned(), ..Remote::default() };
        let now = 1_794_826_800.0;
        let mut s = CostStore::open(&remote, now);
        s.take(vec![piece("-r/s1.jsonl", 900, &answer("a")), piece("-r/s1/subagents/agent-1.jsonl", 70, &answer("b")), piece("-r/s2.jsonl", 5, "")], now).unwrap();
        s.take(vec![piece("../../x.jsonl", 9, "x\n"), piece("-r/a.exe", 9, "x\n")], now).unwrap();
        assert!(!d.path().join("x.jsonl").exists());

        let mut s = CostStore::open(&remote, now + 60.0);
        assert_eq!(s.seen(), BTreeMap::from([("-r/s1.jsonl".into(), 900), ("-r/s1/subagents/agent-1.jsonl".into(), 70), ("-r/s2.jsonl".into(), 5)]));
        s.take(vec![piece("-r/s1.jsonl", 1800, &format!("{}{}", answer("a"), answer("c")))], now).unwrap();
        let mut scan = CostScanner::new(vec![remote.costs_dir().into()]);
        scan.scan(now, "DEMO").unwrap();
        assert_eq!(scan.ledger().len(), 3);
        let week = scan.ledger().view(now, 0).ranges.into_iter().find(|r| r.key == "w1").unwrap();
        assert_eq!(week.series.iter().map(|s| (s.ticket.as_str(), s.mix.total())).collect::<Vec<_>>(), [("DEMO-4258", 3000.0)]);
        assert!(CostStore::open(&remote, now + KEEP_S + 1.0).seen().is_empty());
    }
}
