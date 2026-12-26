//! Lagebild und erkannte Bezüge eines Chats, im Hintergrund (Python
//! `claude/summarize.py` `generate`/`_run_claude` und `ui/uithread.py` `_ensure_chat_info`).
//!
//! Je Anfrage ein Thread: erst Ticket und PR (billig, reine Regex, sofort gemeldet),
//! dann das Lagebild (teuer: `claude -p --safe-mode --model sonnet`, ~8 s Start plus
//! die Antwort).
//! Ob überhaupt neu gefragt wird, entscheidet der Cache in `deck-core`
//! (`summary_cache::plan_summary`); hier sind nur Prozess, Begrenzung und Rückruf.
//!
//! * Je Session läuft höchstens ein Auftrag; adressiert wird über die SESSION, nicht den
//!   Slot (bis das Ergebnis da ist, kann die Kachel längst woanders liegen).
//! * Höchstens [`MAX_CONCURRENT`] `claude`-Prozesse gleichzeitig: ein Lauf ist ein
//!   ~260-MB-Node-Bundle, und beim Vorab-Erzeugen kämen sonst alle Agenten auf einmal.
//! * Zeitlimit; danach wird der Prozess beendet und der alte Cache-Wert bleibt.
//! * Scheitert `claude` (Limit erreicht, abgemeldet, offline), ruht die Session mit
//!   wachsender Pause (`summary_cache::plan_summary`); ins Protokoll kommen der erste
//!   Fehlschlag und die Erholung.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use deck_core::claude::ref_scan::RefScan;
use deck_core::claude::refs::Refs;
use deck_core::claude::summary_cache::{
    SummaryGates, SummaryPlan, cached_brief, cached_refs, cached_summary, ensure_refs, finish_summary, finish_title, forgive_failed_runs,
    plan_summary,
    projects_dir, prune, summary_dir,
};
use deck_core::i18n::Lang;

use crate::fsutil::now_unix;
pub use crate::summary_run::{ClaudeCli, ClaudeRunner, WslClaude};

/// Höchstens so viele `claude`-Läufe gleichzeitig (der Rest wartet im Thread).
pub const MAX_CONCURRENT: usize = 2;
/// So lange gilt eine Anfrage als gestellt: der Takt fragt für wartende Agenten laufend
/// nach, und jede Anfrage kostet einen Thread und einen Blick auf Cache und Transcript.
const REQUEST_GAP: Duration = Duration::from_secs(3);
/// So lange nach der letzten Anfrage bleibt der Lesestand einer Session im Speicher.
const SCAN_KEEP: Duration = Duration::from_secs(600);

/// Lesestand je Session und wann er zuletzt gebraucht wurde.
type Scans = HashMap<String, (Arc<Mutex<RefScan>>, Instant)>;

/// Protokollzeile (die App hängt ihr Log an).
pub type Log = Arc<dyn Fn(String) + Send + Sync>;

/// Fehlschläge in Folge über alle Sessions, fürs Protokoll: gemeldet werden der erste und
/// die Erholung, nicht jeder Versuch.
#[derive(Default)]
struct Health {
    fails: Mutex<u32>,
    log: Mutex<Option<Log>>,
}

impl Health {
    fn note(&self, line: String) {
        if let Some(log) = self.log.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            log(line);
        }
    }

    fn failed(&self, why: &str) {
        let first = {
            let mut n = self.fails.lock().unwrap_or_else(|e| e.into_inner());
            *n += 1;
            *n == 1
        };
        if first {
            let why = if why.is_empty() { "ohne Angabe" } else { why };
            self.note(format!("Lagebild: claude-Aufruf gescheitert ({why}); betroffene Sessions ruhen mit wachsender Pause"));
        }
    }

    fn answered(&self) {
        let fails = std::mem::take(&mut *self.fails.lock().unwrap_or_else(|e| e.into_inner()));
        if fails > 0 {
            self.note(format!("Lagebild: claude antwortet wieder (nach {fails} Fehlschlägen)"));
        }
    }
}

/// Stellschrauben (Modell und Gates aus `deck-core`; 120 s, Sonnet liest bis zu 24 000
/// Zeichen Verlauf).
#[derive(Debug, Clone)]
pub struct SummaryConfig {
    /// `~/.claude/projects`: die Transcripts.
    pub projects: PathBuf,
    /// `state\summaries`: der Cache, zugleich das Arbeitsverzeichnis von `claude`.
    pub cache_dir: PathBuf,
    pub model: String,
    pub timeout: Duration,
    pub gates: SummaryGates,
    /// Jira-Projekt für die Ticket-Erkennung zum Start (`config::JIRA_PROJECT_KEY`); die
    /// App setzt danach das einer Erweiterung, falls es eins gibt (`SummaryService::set_project_key`).
    pub project_key: Option<String>,
    /// Ticket und PR erkennen (`config::TICKET_AUTODETECT`).
    pub detect_refs: bool,
}

impl SummaryConfig {
    pub fn standard(state_dir: &Path) -> SummaryConfig {
        SummaryConfig {
            projects: projects_dir(),
            cache_dir: summary_dir(state_dir),
            model: deck_core::config::HOVER_SUMMARY_MODEL.into(),
            timeout: Duration::from_secs(120),
            gates: SummaryGates::default(),
            project_key: Some(deck_core::config::JIRA_PROJECT_KEY).filter(|k| !k.is_empty()).map(String::from),
            detect_refs: deck_core::config::TICKET_AUTODETECT,
        }
    }
}

/// Was ein Auftrag meldet.
#[derive(Debug, Clone, PartialEq)]
pub enum ChatInfo {
    /// Ticket und PR (kommt zuerst, ohne auf `claude` zu warten).
    Refs(Refs),
    /// Die Zusammenfassung; `None` = keine (Fehlschlag oder nichts zu lesen). Kommt in
    /// jedem Fall als letzte Meldung, danach ist der Auftrag beendet.
    Summary(Option<String>),
}

/// Rückruf: (Session-ID, Meldung), aus dem Hintergrund-Thread.
pub type InfoCallback = Arc<dyn Fn(&str, ChatInfo) + Send + Sync>;

/// Zählende Sperre: höchstens n gleichzeitig.
struct Gate {
    free: Mutex<usize>,
    cv: Condvar,
}

impl Gate {
    fn run<T>(&self, f: impl FnOnce() -> T) -> T {
        let mut n = self.free.lock().unwrap_or_else(|e| e.into_inner());
        while *n == 0 {
            n = self.cv.wait(n).unwrap_or_else(|e| e.into_inner());
        }
        *n -= 1;
        drop(n);
        let out = f();
        *self.free.lock().unwrap_or_else(|e| e.into_inner()) += 1;
        self.cv.notify_one();
        out
    }
}

/// Der Dienst.
pub struct SummaryService {
    cfg: SummaryConfig,
    runner: Arc<dyn ClaudeRunner>,
    gate: Arc<Gate>,
    jobs: Arc<Mutex<HashSet<String>>>,
    /// (Session, mit Lagebild) → wann zuletzt angefragt ([`REQUEST_GAP`]).
    asked: Mutex<HashMap<(String, bool), Instant>>,
    /// Das wirksame Jira-Projekt. Bis Nov. 2026 galt hier fest `PROJ`, auch wenn in den
    /// Einstellungen `DEMO` stand: echte Keys bekamen keinen Vorzug, und aus
    /// „Ticket 4116“ wurde `PROJ-4116`.
    project_key: Mutex<Option<String>>,
    /// Konfigurationsordner des Kontos, unter dem `claude` läuft (`None` = Hauptkonto),
    /// und seit wann (Unix-Sekunden; 0 = seit dem Start).
    account: Mutex<(Option<PathBuf>, f64)>,
    health: Arc<Health>,
    scans: Mutex<Scans>,
}

impl SummaryService {
    pub fn new(cfg: SummaryConfig, runner: Arc<dyn ClaudeRunner>) -> SummaryService {
        let project_key = Mutex::new(cfg.project_key.clone());
        SummaryService {
            cfg,
            runner,
            gate: Arc::new(Gate { free: Mutex::new(MAX_CONCURRENT), cv: Condvar::new() }),
            jobs: Arc::new(Mutex::new(HashSet::new())),
            asked: Mutex::new(HashMap::new()),
            project_key,
            account: Mutex::new((None, 0.0)),
            health: Arc::default(),
            scans: Mutex::default(),
        }
    }

    fn scan_of(&self, session_id: &str) -> Arc<Mutex<RefScan>> {
        let mut scans = self.scans.lock().unwrap_or_else(|e| e.into_inner());
        scans.retain(|_, (_, used)| used.elapsed() < SCAN_KEEP);
        let entry = scans.entry(session_id.to_string()).or_insert_with(|| (Arc::default(), Instant::now()));
        entry.1 = Instant::now();
        entry.0.clone()
    }

    /// Wohin die Protokollzeilen gehen (erster Fehlschlag, Erholung).
    pub fn set_log(&self, log: Log) {
        *self.health.log.lock().unwrap_or_else(|e| e.into_inner()) = Some(log);
    }

    /// Unter welchem Konto `claude` läuft (`None` = Hauptkonto); gilt ab dem nächsten Auftrag.
    pub fn set_account_dir(&self, dir: Option<PathBuf>) {
        let mut account = self.account.lock().unwrap_or_else(|e| e.into_inner());
        if account.0 != dir {
            *account = (dir, now_unix());
        }
    }

    fn account(&self) -> (Option<PathBuf>, f64) {
        self.account.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Projektkürzel (von einer Erweiterung, sonst leer); gilt ab dem nächsten Auftrag.
    pub fn set_project_key(&self, key: Option<&str>) {
        let key = key.map(str::trim).filter(|k| !k.is_empty()).map(String::from);
        *self.project_key.lock().unwrap_or_else(|e| e.into_inner()) = key;
    }

    fn project_key(&self) -> Option<String> {
        self.project_key.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Die echte Fassung mit dem `claude` vom PATH.
    pub fn system(state_dir: &Path) -> SummaryService {
        SummaryService::new(SummaryConfig::standard(state_dir), Arc::new(ClaudeCli))
    }

    /// Für Agenten in WSL: Transcripts aus `projects` (über `\\wsl.localhost`), `claude`
    /// aus der Distro.
    pub fn system_wsl(state_dir: &Path, projects: PathBuf, distro: &str) -> SummaryService {
        let cfg = SummaryConfig { projects, ..SummaryConfig::standard(state_dir) };
        SummaryService::new(cfg, Arc::new(WslClaude { distro: distro.to_string() }))
    }

    /// Für Agenten auf einem Server: Transcripts aus dem Spiegel, `claude` vom Laptop.
    pub fn system_mirror(state_dir: &Path, projects: PathBuf) -> SummaryService {
        SummaryService::new(SummaryConfig { projects, ..SummaryConfig::standard(state_dir) }, Arc::new(ClaudeCli))
    }

    /// Nur der Cache, ohne Transcript und ohne Prozess (für den Hover sofort).
    pub fn cached_summary(&self, session_id: &str) -> Option<String> {
        cached_summary(&self.cfg.cache_dir, session_id)
    }

    /// Das ganze Lagebild aus dem Cache und wann es entstand (Unix-Sekunden).
    pub fn cached_brief(&self, session_id: &str) -> Option<(deck_core::claude::briefing::Briefing, f64)> {
        cached_brief(&self.cfg.cache_dir, session_id)
    }

    /// Nur die schon erkannten Bezüge.
    pub fn cached_refs(&self, session_id: &str) -> Refs {
        cached_refs(&self.cfg.cache_dir, session_id, self.project_key().as_deref())
    }

    /// Alte Cache-Dateien längst geschlossener Sessions entfernen (einmal beim Start).
    pub fn prune(&self, max_age_days: f64) {
        prune(&self.cfg.cache_dir, max_age_days, std::time::SystemTime::now());
    }

    /// Bezüge und (mit `summarize`) Zusammenfassung im Hintergrund sicherstellen. `false`
    /// = für diese Session läuft schon ein Auftrag (dessen Meldungen kommen ja) oder
    /// dieselbe Anfrage kam eben erst ([`REQUEST_GAP`]).
    pub fn request(&self, session_id: &str, cwd: Option<&str>, lang: Lang, summarize: bool, on_info: InfoCallback) -> bool {
        if session_id.is_empty() {
            return false;
        }
        let key = (session_id.to_string(), summarize);
        {
            let mut asked = self.asked.lock().unwrap_or_else(|e| e.into_inner());
            asked.retain(|_, at| at.elapsed() < REQUEST_GAP);
            if asked.contains_key(&key) {
                return false;
            }
            if !self.jobs.lock().unwrap_or_else(|e| e.into_inner()).insert(session_id.to_string()) {
                return false;
            }
            asked.insert(key, Instant::now());
        }
        let job = Job {
            cfg: SummaryConfig { project_key: self.project_key(), ..self.cfg.clone() },
            runner: self.runner.clone(),
            gate: self.gate.clone(),
            jobs: self.jobs.clone(),
            sid: session_id.to_string(),
            cwd: cwd.map(String::from),
            account: self.account(),
            health: self.health.clone(),
            scan: self.scan_of(session_id),
        };
        let spawned = std::thread::Builder::new().name("chat-info".into()).spawn(move || job.run(lang, summarize, &on_info));
        if spawned.is_err() {
            self.jobs.lock().unwrap_or_else(|e| e.into_inner()).remove(session_id);
            return false;
        }
        true
    }

    /// Zusammenfassung sicherstellen, BLOCKIEREND (nie im UI-Thread aufrufen).
    pub fn generate(&self, session_id: &str, cwd: Option<&str>, lang: Lang) -> Option<String> {
        let run = Run { runner: self.runner.as_ref(), gate: &self.gate, account: self.account(), health: &self.health };
        generate(&self.cfg, &run, session_id, cwd, lang)
    }
}

/// Womit ein Lagebild-Lauf `claude` erreicht.
struct Run<'a> {
    runner: &'a dyn ClaudeRunner,
    gate: &'a Gate,
    account: (Option<PathBuf>, f64),
    health: &'a Health,
}

struct Job {
    cfg: SummaryConfig,
    runner: Arc<dyn ClaudeRunner>,
    gate: Arc<Gate>,
    jobs: Arc<Mutex<HashSet<String>>>,
    sid: String,
    cwd: Option<String>,
    account: (Option<PathBuf>, f64),
    health: Arc<Health>,
    scan: Arc<Mutex<RefScan>>,
}

impl Job {
    fn run(self, lang: Lang, summarize: bool, on_info: &InfoCallback) {
        let sid = self.sid.clone();
        // Was immer hier schiefgeht: der Auftrag muss aus `jobs` heraus, sonst kommt
        // für diese Session nie wieder eine Zusammenfassung.
        let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            if self.cfg.detect_refs {
                let mut scan = self.scan.lock().unwrap_or_else(|e| e.into_inner());
                let refs = ensure_refs(&mut scan, &self.cfg.projects, &self.cfg.cache_dir, &sid, self.cwd.as_deref(), self.cfg.project_key.as_deref());
                drop(scan);
                on_info(&sid, ChatInfo::Refs(refs));
            }
            let run = Run { runner: self.runner.as_ref(), gate: &self.gate, account: self.account.clone(), health: &self.health };
            if summarize { generate(&self.cfg, &run, &sid, self.cwd.as_deref(), lang) } else { None }
        }));
        self.jobs.lock().unwrap_or_else(|e| e.into_inner()).remove(&sid);
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| on_info(&sid, ChatInfo::Summary(out.unwrap_or(None)))));
    }
}

fn generate(cfg: &SummaryConfig, run: &Run, sid: &str, cwd: Option<&str>, lang: Lang) -> Option<String> {
    let lang = lang.setting_value();
    let (account_dir, account_since) = &run.account;
    // Die Pause galt dem alten Konto: unter dem neuen darf gleich wieder gefragt werden.
    forgive_failed_runs(&cfg.cache_dir, sid, *account_since);
    match plan_summary(&cfg.projects, &cfg.cache_dir, sid, cwd, lang, now_unix(), cfg.gates) {
        SummaryPlan::Cached(text) => text,
        SummaryPlan::Generate { prompt, size, cached, prompts } => {
            let out = run.gate.run(|| run.runner.run_as(&prompt, &cfg.model, cfg.timeout, &cfg.cache_dir, account_dir.as_deref()));
            match &out {
                Ok(text) if deck_core::claude::briefing::parse(text).is_some() => run.health.answered(),
                Ok(_) => run.health.failed("Antwort ohne Lagebild"),
                Err(why) => run.health.failed(why),
            }
            let out = out.ok();
            // Den Titel zeigt die Statuszeile ab ihrem nächsten Takt (`deck-hooks/src/statusline.rs`).
            if finish_title(&cfg.cache_dir, sid, out.as_deref(), prompts, now_unix(), Default::default()).is_some() {
                // Ohne den Text: er kann Namen von Kunden enthalten und steht in `title_history`.
                run.health.note(format!("Titel: Session {} hat nach {prompts} Nachrichten einen neuen", sid.get(..8).unwrap_or(sid)));
            }
            finish_summary(&cfg.cache_dir, sid, out.as_deref(), size, lang, now_unix(), cached)
        }
    }
}

#[cfg(test)]
#[path = "summary_tests.rs"]
mod tests;
