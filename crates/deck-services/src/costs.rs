//! Tokenkosten je Ticket aus den Transcripts von Claude Code, im Hintergrund gelesen.
//!
//! Ein Thread liest alle 60 s die Dateien `projects/**/*.jsonl` jedes Kontos (Sitzungen
//! und darunter ihre Subagenten) und verbucht jede Antwort samt den Ticket-Hinweisen ihrer
//! Datei (`deck_core::costs`). Weitere Konten teilen sich `projects` meist per Junction
//! mit dem Hauptkonto: gleiche Ordner werden darum nur einmal gelesen (aufgelöster Pfad),
//! und eine Antwort, die trotzdem zweimal auftaucht, zählt der Ledger einmal.
//!
//! Gelesen wird inkrementell: je Datei der Byte-Versatz bis zur letzten vollständigen
//! Zeile; eine Zeile ohne `\n` am Ende schreibt Claude Code gerade noch. Dateien, die seit
//! 31 Tagen nicht geändert wurden, werden nicht geöffnet.
//!
//! Inhalte aus den Transcripts kommen nie ins Protokoll, nur Anzahlen, Dauern und
//! Modellnamen.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, UNIX_EPOCH};

use deck_core::costs::{CostLedger, CostView, TicketRules};

use crate::fsutil::now_unix;

#[path = "costs_cache.rs"]
mod cache;
use cache::Cache;

/// Takt des Dienstes.
pub const SCAN_SECONDS: u64 = 60;
/// So weit zurück wird gelesen und gemerkt (die Ansicht zeigt höchstens 30 Tage und den
/// Vergleich mit dem Zeitraum davor, soweit die Transcripts reichen).
const KEEP_S: f64 = 31.0 * 86_400.0;

/// Protokoll der App (eine Zeile je Aufruf).
pub type Log = Arc<dyn Fn(&str) + Send + Sync>;

/// Darf der Ordner jetzt gelesen werden? Ein gesperrter wird nicht einmal aufgelöst, was von
/// ihm schon gezählt ist, bleibt.
pub type Gate = Arc<dyn Fn(&Path) -> bool + Send + Sync>;

/// Abstand der Ortszeit zu UTC in Sekunden (MEZ: 3600) zum Zeitpunkt `now`.
pub fn local_offset_s(now: f64) -> i64 {
    use chrono::{Local, Offset, TimeZone};
    Local.timestamp_opt(now.floor() as i64, 0).single().map_or(0, |dt| i64::from(dt.offset().fix().local_minus_utc()))
}

/// Was ein Lauf getan hat.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ScanStats {
    pub files_read: usize,
    pub bytes_read: u64,
    pub files_failed: usize,
    /// Wurzeln, die es gibt und die sich lesen ließen.
    pub roots_read: usize,
}

/// Der inkrementelle Leser. Ohne Thread, damit Tests ihn direkt treiben.
pub struct CostScanner {
    roots: Vec<PathBuf>,
    ledger: CostLedger,
    offsets: HashMap<PathBuf, u64>,
    gate: Gate,
    rules: TicketRules,
}

impl CostScanner {
    pub fn new(roots: Vec<PathBuf>) -> CostScanner {
        CostScanner { roots, ledger: CostLedger::default(), offsets: HashMap::new(), gate: Arc::new(|_| true), rules: TicketRules::default() }
    }

    /// Eigene Regeln, welcher Ordner zu welchem Ticket gehört (Erweiterungen).
    pub fn with_rules(mut self, rules: TicketRules) -> CostScanner {
        self.rules = rules;
        self.ledger = CostLedger::with_rules(rules);
        self
    }

    pub fn with_gate(mut self, gate: Gate) -> CostScanner {
        self.gate = gate;
        self
    }

    /// Alles vergessen, der nächste Lauf liest jede Datei von vorn.
    pub fn restart(&mut self, roots: Vec<PathBuf>) {
        self.roots = roots;
        self.ledger = CostLedger::with_rules(self.rules);
        self.offsets.clear();
    }

    pub fn ledger(&self) -> &CostLedger {
        &self.ledger
    }

    /// Ein Lauf. Fehler nur, wenn es Wurzeln gibt, aber keine lesbar ist.
    pub fn scan(&mut self, now: f64, prefix: &str) -> io::Result<ScanStats> {
        let mut stats = ScanStats::default();
        let mut files = Vec::new();
        let mut last_err = None;
        let open: Vec<PathBuf> = self.roots.iter().filter(|r| (self.gate)(r)).cloned().collect();
        for root in unique_roots(&open) {
            match collect_jsonl(&root, &mut files, true) {
                Ok(()) => stats.roots_read += 1,
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => last_err = Some(e),
            }
        }
        if let (0, Some(e)) = (stats.roots_read, last_err) {
            return Err(e);
        }
        for (path, meta) in files {
            match self.read_new(&path, &meta, now - KEEP_S, prefix) {
                Ok(0) => {}
                Ok(n) => {
                    stats.files_read += 1;
                    stats.bytes_read += n;
                }
                Err(_) => stats.files_failed += 1,
            }
        }
        self.ledger.prune(now - KEEP_S);
        Ok(stats)
    }

    fn read_new(&mut self, path: &Path, meta: &fs::Metadata, since: f64, prefix: &str) -> io::Result<u64> {
        let modified = meta.modified()?.duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64());
        if modified < since {
            return Ok(0);
        }
        let mut offset = self.offsets.get(path).copied().unwrap_or(0);
        if meta.len() < offset {
            offset = 0; // neu geschrieben; doppelte Antworten fängt die message.id ab
        }
        if meta.len() == offset {
            return Ok(0);
        }
        let (key, parent) = file_key(path);
        let mut file = File::open(path)?;
        file.seek(SeekFrom::Start(offset))?;
        let mut reader = BufReader::with_capacity(1 << 16, file);
        let mut buf = Vec::new();
        let start = offset;
        loop {
            buf.clear();
            let n = reader.read_until(b'\n', &mut buf)?;
            if n == 0 || buf.last() != Some(&b'\n') {
                break;
            }
            offset += n as u64;
            if let Ok(line) = std::str::from_utf8(&buf) {
                self.ledger.add_line(&key, parent.as_deref(), line.trim_end(), prefix);
            }
        }
        self.offsets.insert(path.to_path_buf(), offset);
        Ok(offset - start)
    }
}

/// Die Wurzeln ohne Doppelte: aufgelöst, damit eine Junction auf `projects` des
/// Hauptkontos nicht ein zweites Mal gelesen wird. Was sich nicht auflösen lässt (fehlt),
/// bleibt, wie es ist.
fn unique_roots(roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for r in roots {
        let real = fs::canonicalize(r).unwrap_or_else(|_| r.clone());
        if !out.contains(&real) {
            out.push(real);
        }
    }
    out
}

/// Schlüssel einer Transcript-Datei: die Sitzung (Dateiname ohne `.jsonl`); ein Subagent
/// unter `<sitzung>/subagents/agent-x.jsonl` bekommt `<sitzung>/agent-x` und als Eltern
/// die Sitzung.
pub fn file_key(path: &Path) -> (String, Option<String>) {
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_string();
    let parent_dir = path.parent();
    let is_sub = parent_dir.and_then(Path::file_name).and_then(|n| n.to_str()) == Some("subagents");
    if is_sub && let Some(session) = parent_dir.and_then(Path::parent).and_then(Path::file_name).and_then(|n| n.to_str()) {
        return (format!("{session}/{stem}"), Some(session.to_string()));
    }
    (stem, None)
}

/// Größe und Änderungszeit kommen aus dem Ordnereintrag: jede Datei einzeln zu fragen hieß
/// bei Tausenden Transcripts ebenso viele Zugriffe je Minute.
fn collect_jsonl(dir: &Path, out: &mut Vec<(PathBuf, fs::Metadata)>, is_root: bool) -> io::Result<()> {
    let entries = match fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) if is_root => return Err(e),
        Err(_) => return Ok(()),
    };
    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else { continue };
        let path = entry.path();
        if kind.is_dir() {
            collect_jsonl(&path, out, false)?;
        } else if kind.is_file() && path.extension().is_some_and(|e| e.eq_ignore_ascii_case("jsonl"))
            && let Ok(meta) = entry.metadata()
        {
            out.push((path, meta));
        }
    }
    Ok(())
}

#[derive(Default)]
struct Health {
    first_done: bool,
    root_error: bool,
    files_failed: usize,
    unpriced: usize,
}

/// Was der Takt des Decks vorgibt; ein Wechsel liest beim nächsten Lauf alles neu, denn
/// gelesene Zeilen tragen ihr Ticket schon.
#[derive(Default, PartialEq)]
struct Wanted {
    roots: Vec<PathBuf>,
    prefix: String,
}

struct State {
    scanner: Mutex<CostScanner>,
    cache: Mutex<Cache>,
    /// Letzte Ansicht und ihre Nummer (zählt bei jeder Änderung hoch).
    view: Mutex<(u64, Option<CostView>)>,
    wanted: Mutex<Wanted>,
    /// `wanted` hat sich geändert: der nächste Lauf fängt von vorn an.
    reset: Mutex<bool>,
    health: Mutex<Health>,
    generation: Mutex<u64>,
    cv: Condvar,
    log: Log,
}

/// Der Hintergrund-Dienst.
pub struct CostService {
    state: Arc<State>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl CostService {
    /// `cache`: Datei für das Gedächtnis zwischen zwei Starts (Tests: keine).
    pub fn new(log: Log, gate: Gate, cache: Option<PathBuf>) -> CostService {
        CostService::with_rules(log, gate, cache, TicketRules::default())
    }

    /// Wie [`CostService::new`], mit eigenen Ticket-Regeln.
    pub fn with_rules(log: Log, gate: Gate, cache: Option<PathBuf>, rules: TicketRules) -> CostService {
        CostService {
            state: Arc::new(State {
                scanner: Mutex::new(CostScanner::new(Vec::new()).with_gate(gate).with_rules(rules)),
                cache: Mutex::new(Cache::at(cache)),
                view: Mutex::new((0, None)),
                wanted: Mutex::new(Wanted::default()),
                reset: Mutex::new(false),
                health: Mutex::new(Health::default()),
                generation: Mutex::new(0),
                cv: Condvar::new(),
                log,
            }),
            thread: Mutex::new(None),
        }
    }

    /// Ordner `projects` aller Konten und Projektkürzel. Vor `start` setzen, sonst liest der
    /// erste Lauf mit den falschen. Billig, wenn sich nichts geändert hat (ruft der Takt).
    pub fn set_input(&self, roots: Vec<PathBuf>, prefix: &str) {
        let next = Wanted { roots, prefix: prefix.to_string() };
        let mut w = lock(&self.state.wanted);
        if *w != next {
            *w = next;
            // Nicht hier neu anfangen: ein laufender Lauf hält den Leser Sekunden lang.
            *lock(&self.state.reset) = true;
            self.state.cv.notify_all();
        }
    }

    /// Thread starten; `wake`, wenn sich die Ansicht geändert hat. Zweiter Aufruf: nichts.
    pub fn start(&self, wake: impl Fn() + Send + Sync + 'static) {
        let mut t = lock(&self.thread);
        if t.is_some() {
            return;
        }
        let generation = *lock(&self.state.generation);
        let st = self.state.clone();
        *t = std::thread::Builder::new().name("costs".into()).spawn(move || run(&st, generation, &wake)).ok();
    }

    pub fn stop(&self) {
        *lock(&self.state.generation) += 1;
        self.state.cv.notify_all();
        lock(&self.thread).take();
    }

    /// Letzte Ansicht; `None` vor dem ersten Lauf.
    pub fn view(&self) -> Option<CostView> {
        lock(&self.state.view).1.clone()
    }

    /// Die Ansicht, wenn sie neuer ist als Nummer `seen`: (neue Nummer, Ansicht).
    pub fn view_since(&self, seen: u64) -> Option<(u64, Option<CostView>)> {
        let v = lock(&self.state.view);
        (v.0 != seen).then(|| v.clone())
    }

    /// Ein Lauf, synchron (Tests); `true` = Ansicht geändert.
    pub fn scan_now(&self, now: f64) -> bool {
        scan(&self.state, now)
    }
}

impl Drop for CostService {
    fn drop(&mut self) {
        self.stop();
    }
}

fn scan(st: &State, now: f64) -> bool {
    let began = Instant::now();
    let (roots, prefix) = {
        let w = lock(&st.wanted);
        (w.roots.clone(), w.prefix.clone())
    };
    let mut scanner = lock(&st.scanner);
    if std::mem::take(&mut *lock(&st.reset)) {
        scanner.restart(roots);
    }
    let mut cache = lock(&st.cache);
    cache.load(&mut scanner, now, &prefix);
    let result = scanner.scan(now, &prefix);
    if result.as_ref().is_ok_and(|s| s.bytes_read > 0)
        && let Err(e) = cache.save(&mut scanner, now, &prefix)
    {
        (st.log)(&format!("Kosten: Gedächtnis nicht gespeichert ({:?}), der nächste Start liest alles neu", e.kind()));
    }
    drop(cache);
    let view = scanner.ledger().view(now, local_offset_s(now));
    let replies = scanner.ledger().len();
    let unpriced: Vec<String> = scanner.ledger().unpriced.iter().map(|(m, n)| format!("{m} ({n})")).collect();
    drop(scanner);
    report(st, &result, replies, &unpriced, began);
    let mut cur = lock(&st.view);
    let changed = cur.1.as_ref() != Some(&view);
    if changed {
        *cur = (cur.0 + 1, Some(view));
    }
    changed
}

/// Ins Protokoll nur Wechsel: erster Lauf, Ordner unlesbar und wieder lesbar, neue
/// Modelle ohne Preis.
fn report(st: &State, result: &io::Result<ScanStats>, replies: usize, unpriced: &[String], began: Instant) {
    let mut h = lock(&st.health);
    match result {
        Err(e) => {
            if !h.root_error {
                (st.log)(&format!("Kosten: Transcript-Ordner nicht lesbar ({:?})", e.kind()));
                h.root_error = true;
            }
        }
        Ok(stats) => {
            if h.root_error {
                (st.log)("Kosten: Transcript-Ordner wieder lesbar");
                h.root_error = false;
            }
            if !h.first_done {
                h.first_done = true;
                (st.log)(&format!(
                    "Kosten: erster Lauf {} Ordner, {} Dateien, {} MB, {} Antworten, {} ms",
                    stats.roots_read,
                    stats.files_read,
                    stats.bytes_read / 1_048_576,
                    replies,
                    began.elapsed().as_millis()
                ));
            }
            if (stats.files_failed > 0) != (h.files_failed > 0) {
                (st.log)(&format!("Kosten: {} Dateien nicht lesbar", stats.files_failed));
            }
            h.files_failed = stats.files_failed;
            if unpriced.len() != h.unpriced {
                // Ein neues Modell ohne Preis zählt nicht mit, bis `PRICES` es kennt.
                (st.log)(&format!("Kosten: Antworten ohne Preis, Modelle {}", unpriced.join(", ")));
                h.unpriced = unpriced.len();
            }
        }
    }
}

fn run(st: &State, generation: u64, wake: &dyn Fn()) {
    loop {
        let changed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| scan(st, now_unix()))).unwrap_or(false);
        if changed {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(wake));
        }
        let g = lock(&st.generation);
        let g = if *g == generation && !*lock(&st.reset) {
            st.cv.wait_timeout(g, Duration::from_secs(SCAN_SECONDS)).map(|(g, _)| g).unwrap_or_else(|e| e.into_inner().0)
        } else {
            g
        };
        if *g != generation {
            return;
        }
    }
}

#[cfg(test)]
#[path = "costs_tests.rs"]
mod tests;
