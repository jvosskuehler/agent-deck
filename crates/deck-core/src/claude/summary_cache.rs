//! Transcript finden, Zusammenfassung und erkannte Bezüge je Session cachen, und
//! entscheiden, wann `claude` neu gefragt wird.
//!
//! Ein `claude`-Aufruf ist schwer (~8 s Startup). Darum wird je Session eine kleine
//! JSON-Datei in `state\summaries\` gehalten und nur bei echtem Zuwachs des Transcripts
//! neu erzeugt. Die Zusammenfassung ist das Lagebild aus `briefing.rs`: `brief` hält
//! die vier Felder, `summary` die Kurzform für den Hover. Ticket-Scan und Zusammenfassung teilen sich diese Datei; jeder ersetzt
//! nur seine eigenen Felder (`merge_cache`), damit der eine den anderen nicht
//! überbügelt. Den `claude`-Prozess startet die App: `plan_summary` sagt ihr, ob und mit
//! welchem Prompt, `finish_summary` nimmt die Antwort entgegen.

use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};

use crate::claude::ref_scan::RefScan;
use crate::claude::refs::Refs;
use crate::claude::briefing::{self, BRIEF_VERSION, Briefing};
use crate::claude::summarize::{enc_cwd, turn_of};
use crate::claude::title::{self, TitleRules, TitleState};
use crate::paths::{load_json, save_json};
use crate::field::number;

/// `projects` in Claude Codes Konfigurationsordner (`paths::claude_dir`): die Transcripts.
pub fn projects_dir() -> PathBuf {
    crate::paths::claude_dir().join("projects")
}

/// `state\summaries`: der Cache.
pub fn summary_dir(state_dir: &Path) -> PathBuf {
    state_dir.join("summaries")
}

fn mtime(p: &Path) -> Option<std::time::SystemTime> {
    fs::metadata(p).and_then(|m| m.modified()).ok()
}

fn size_of(p: &Path) -> u64 {
    fs::metadata(p).map(|m| m.len()).unwrap_or(0)
}

/// Transcript einer Session: erst der Direktweg über das kodierte cwd, sonst über die
/// (eindeutige) Session-ID in allen Projektordnern; das deckt auch ein worktree-cwd ab.
/// Mehrere Treffer: der zuletzt geänderte. Das Ergebnis der Suche gilt eine Weile
/// ([`FOUND_FOR`]): ein Chat, der den Ordner gewechselt hat, verfehlt den Direktweg immer.
pub fn transcript_path(projects: &Path, session_id: &str, cwd: Option<&str>) -> Option<PathBuf> {
    if session_id.is_empty() {
        return None;
    }
    let file = format!("{session_id}.jsonl");
    if let Some(cwd) = cwd.filter(|c| !c.is_empty()) {
        let direct = projects.join(enc_cwd(cwd)).join(&file);
        if direct.is_file() {
            return Some(direct);
        }
    }
    let key = (projects.to_path_buf(), session_id.to_string());
    let known = FOUND.lock().unwrap_or_else(|e| e.into_inner()).get(&key).filter(|(_, at)| at.elapsed() < FOUND_FOR).map(|(p, _)| p.clone());
    if let Some(path) = known.filter(|p| p.is_file()) {
        return Some(path);
    }
    let found = search(projects, &file)?;
    let mut memo = FOUND.lock().unwrap_or_else(|e| e.into_inner());
    memo.retain(|_, (_, at)| at.elapsed() < FOUND_FOR);
    memo.insert(key, (found.clone(), Instant::now()));
    Some(found)
}

/// So lange gilt ein gefundenes Transcript, bevor wieder alle Ordner durchsucht werden.
const FOUND_FOR: Duration = Duration::from_secs(60);
type Found = HashMap<(PathBuf, String), (PathBuf, Instant)>;
static FOUND: std::sync::LazyLock<Mutex<Found>> = std::sync::LazyLock::new(Default::default);

fn search(projects: &Path, file: &str) -> Option<PathBuf> {
    fs::read_dir(projects)
        .ok()?
        .flatten()
        // Wie Pythons glob: `*` trifft keine Namen mit führendem Punkt.
        .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
        .map(|e| e.path().join(file))
        .filter(|p| p.is_file())
        .max_by_key(|p| mtime(p))
}

/// Die Datensätze, aus denen das Lagebild entsteht: Gesprächszüge und Antworten. Ergebnisse
/// der Werkzeuge fallen gleich beim Lesen weg, sie machen den Großteil der Datei aus und
/// belegten geparst ein Vielfaches ihrer Größe im Speicher.
fn read_talk(path: &Path) -> Vec<Value> {
    let Ok(file) = fs::File::open(path) else { return Vec::new() };
    BufReader::with_capacity(1 << 16, file)
        .split(b'\n')
        .map_while(Result::ok)
        .filter_map(|line| serde_json::from_str::<Value>(String::from_utf8_lossy(&line).trim()).ok())
        .filter(|rec| rec.get("type").and_then(Value::as_str) == Some("assistant") || turn_of(rec).is_some())
        .collect()
}

fn cache_path(dir: &Path, session_id: &str) -> PathBuf {
    dir.join(format!("{session_id}.json"))
}

/// Cache-Datei der Session (fehlt/kaputt → `None`).
pub fn read_cache(dir: &Path, session_id: &str) -> Option<Map<String, Value>> {
    if session_id.is_empty() {
        return None;
    }
    match load_json(&cache_path(dir, session_id)) {
        Some(Value::Object(m)) => Some(m),
        _ => None,
    }
}

fn text_field(cache: &Map<String, Value>, key: &str) -> String {
    cache.get(key).and_then(Value::as_str).unwrap_or_default().to_string()
}

/// Nur die schon gecachte Zusammenfassung (schnell, kein Prozess).
pub fn cached_summary(dir: &Path, session_id: &str) -> Option<String> {
    let c = read_cache(dir, session_id)?;
    Some(text_field(&c, "summary")).filter(|s| !s.is_empty())
}

/// Das ganze Lagebild der Session (Ziel, Stand, offene Frage, nächster Schritt) und
/// wann es entstand (Unix-Sekunden); nur im heutigen Format.
pub fn cached_brief(dir: &Path, session_id: &str) -> Option<(Briefing, f64)> {
    let c = read_cache(dir, session_id)?;
    if c.get("brief_v").and_then(Value::as_u64) != Some(BRIEF_VERSION) {
        return None;
    }
    Some((Briefing::from_json(c.get("brief")?)?, number(c.get("ts")).unwrap_or(0.0)))
}

/// Nur die schon erkannten Bezüge, ohne das Transcript zu lesen; nur, wenn sie mit der
/// heutigen Rechnung und diesem Jira-Projekt erkannt wurden.
pub fn cached_refs(dir: &Path, session_id: &str, project: Option<&str>) -> Refs {
    let c = read_cache(dir, session_id).unwrap_or_default();
    if c.get("refs_key").and_then(Value::as_str) != Some(refs_key(project).as_str()) {
        return Refs::default();
    }
    refs_of(&c)
}

/// Die Bezüge aus einer Cache-Datei.
fn refs_of(c: &Map<String, Value>) -> Refs {
    Refs {
        ticket: text_field(c, "ticket"),
        pr: text_field(c, "pr"),
        worktree: text_field(c, "wt_dir"),
        worktree_writes: c.get("wt_writes").and_then(Value::as_bool).unwrap_or(false),
    }
}

/// Cache frisch lesen und nur die übergebenen Felder ersetzen.
pub fn merge_cache(dir: &Path, session_id: &str, fields: Vec<(&str, Value)>) -> std::io::Result<Map<String, Value>> {
    let mut data = read_cache(dir, session_id).unwrap_or_default();
    for (k, v) in fields {
        data.insert(k.into(), v);
    }
    save_json(&cache_path(dir, session_id), &Value::Object(data.clone()))?;
    Ok(data)
}

/// Ticket-ID und PR-Nummer der Session bestimmen und cachen. Rein lokal (Regex), aber
/// das Transcript kann ein paar MB haben: nicht im UI-Thread aufrufen. Neu gescannt wird
/// nur, wenn sich die Größe geändert hat; schon gefundene Werte bleiben stehen, wenn ein
/// neuer Scan nichts findet (ein gekürztes Transcript soll sie nicht löschen). Das gilt
/// nur für Werte derselben Rechnung: steht im Cache eine andere [`REFS_VERSION`] oder ein
/// anderes Jira-Projekt, zählt er nicht (sonst hielte sich ein früher falsch geratenes
/// Ticket für immer). `scan` ist der Stand dieser Session vom letzten Mal: gelesen wird
/// nur, was dazukam.
pub fn ensure_refs(scan: &mut RefScan, projects: &Path, dir: &Path, session_id: &str, cwd: Option<&str>, project: Option<&str>) -> Refs {
    if session_id.is_empty() {
        return Refs::default();
    }
    let cache = read_cache(dir, session_id).unwrap_or_default();
    let key = refs_key(project);
    let same = cache.get("refs_key").and_then(Value::as_str) == Some(key.as_str());
    let old = if same { refs_of(&cache) } else { Refs::default() };
    let Some(path) = transcript_path(projects, session_id, cwd) else { return old };
    let size = size_of(&path);
    if same && cache.get("refs_size").and_then(Value::as_u64) == Some(size) {
        return old;
    }
    let Ok((found, wt)) = scan.advance(&path, project) else { return old };
    let (worktree, worktree_writes) = match wt {
        Some(w) => (w.dir, w.writes > 0),
        None => (old.worktree, old.worktree_writes),
    };
    let refs = Refs {
        ticket: if found.ticket.is_empty() { old.ticket } else { found.ticket },
        pr: if found.pr.is_empty() { old.pr } else { found.pr },
        worktree,
        worktree_writes,
    };
    let _ = merge_cache(
        dir,
        session_id,
        vec![
            ("refs_size", size.into()),
            ("refs_key", key.into()),
            ("ticket", refs.ticket.clone().into()),
            ("pr", refs.pr.clone().into()),
            ("wt_dir", refs.worktree.clone().into()),
            ("wt_writes", refs.worktree_writes.into()),
        ],
    );
    refs
}

/// Stand der Chat-Erkennung. Hochzählen, wenn sich die Rechnung in `refs.rs` oder
/// `worktree_use.rs` ändert: dann wird jedes Transcript einmal neu gelesen.
/// 3: worktree aus den Werkzeugaufrufen (`wt_dir`, `wt_writes`).
pub const REFS_VERSION: u32 = 3;

/// Wofür die gecachten Bezüge gelten: Version der Rechnung und Jira-Projekt.
fn refs_key(project: Option<&str>) -> String {
    format!("v{REFS_VERSION}|{}", project.unwrap_or("").trim().to_uppercase())
}

/// Stellschrauben der Neu-Erzeugung (Python-Vorgaben in `Default`).
#[derive(Debug, Clone, Copy)]
pub struct SummaryGates {
    /// So viele Bytes muss das Transcript seit dem letzten Lauf gewachsen sein.
    pub min_growth: u64,
    /// So viele Sekunden muss der letzte Lauf her sein (deckelt schnelles Hin und Her).
    pub cooldown: f64,
    /// Zeichenbudget des Digests.
    pub max_chars: usize,
}

impl Default for SummaryGates {
    fn default() -> Self {
        // Jeder neue Zug zählt: gefragt wird ohnehin nur, wenn der Agent gerade nicht
        // arbeitet (die App wärmt nur ruhende Agenten vor). Der Auszug darf groß sein,
        // das Modell ist Sonnet.
        SummaryGates { min_growth: 500, cooldown: 30.0, max_chars: 24_000 }
    }
}

/// Längste Pause (s) nach wiederholt gescheiterten Läufen.
const RETRY_MAX_S: f64 = 3600.0;

/// So lange (s) ruht eine Session nach `fails` gescheiterten Läufen in Folge: doppelt so
/// lange je Fehlschlag. Ein gescheiterter Lauf (Limit erreicht, abgemeldet, offline)
/// kostet jedes Mal einen `claude`-Prozess, und ohne Pause käme alle paar Sekunden einer.
fn retry_wait(fails: u64, cooldown: f64) -> f64 {
    (cooldown * 2f64.powi(fails.min(16) as i32)).min(RETRY_MAX_S)
}

/// Fehlschläge von vor `since` (Unix-Sekunden) vergessen: sie galten einem anderen Konto.
pub fn forgive_failed_runs(dir: &Path, session_id: &str, since: f64) {
    let Some(cache) = read_cache(dir, session_id) else { return };
    let fails = cache.get("try_fails").and_then(Value::as_u64).unwrap_or(0);
    if fails > 0 && number(cache.get("try_ts")).unwrap_or(0.0) < since {
        let _ = merge_cache(dir, session_id, vec![("try_fails", 0.into())]);
    }
}

/// Was die App für eine Session tun soll.
#[derive(Debug, Clone, PartialEq)]
pub enum SummaryPlan {
    /// Nichts aufrufen; das ist der Stand (eventuell keiner).
    Cached(Option<String>),
    /// `claude` mit diesem Prompt fragen und die Antwort an `finish_summary` und
    /// `finish_title` geben; `prompts` = getippte Nachrichten bis hier.
    Generate { prompt: String, size: u64, cached: Option<String>, prompts: usize },
}

/// Entscheiden, ob neu erzeugt wird: ohne Cache, bei anderer Sprache, bei einem
/// Lagebild in altem Format, oder wenn das Transcript um `min_growth` gewachsen UND der
/// letzte Lauf `cooldown` her ist. Nach einem gescheiterten Lauf in keinem Fall vor
/// Ablauf von [`retry_wait`].
pub fn plan_summary(
    projects: &Path,
    dir: &Path,
    session_id: &str,
    cwd: Option<&str>,
    lang: &str,
    now: f64,
    gates: SummaryGates,
) -> SummaryPlan {
    if session_id.is_empty() {
        return SummaryPlan::Cached(None);
    }
    let cache = read_cache(dir, session_id).unwrap_or_default();
    let cached = Some(text_field(&cache, "summary")).filter(|s| !s.is_empty());
    let Some(path) = transcript_path(projects, session_id, cwd) else { return SummaryPlan::Cached(cached) };
    let size = size_of(&path);
    let fails = cache.get("try_fails").and_then(Value::as_u64).unwrap_or(0);
    if fails > 0 && now - number(cache.get("try_ts")).unwrap_or(0.0) < retry_wait(fails, gates.cooldown) {
        return SummaryPlan::Cached(cached);
    }
    // Alt-Caches ohne "lang" gelten als deutsch.
    let cache_lang = cache.get("lang").and_then(Value::as_str).unwrap_or("german");
    let current = cache.get("brief_v").and_then(Value::as_u64) == Some(BRIEF_VERSION);
    if cached.is_some() && cache_lang == lang && current {
        let grown = size as f64 - number(cache.get("size")).unwrap_or(0.0).trunc();
        let age = now - number(cache.get("ts")).unwrap_or(0.0);
        if grown < gates.min_growth as f64 || age < gates.cooldown {
            return SummaryPlan::Cached(cached);
        }
    }
    let records = read_talk(&path);
    let digest = briefing::build_digest(&records, gates.max_chars);
    if digest.is_empty() {
        return SummaryPlan::Cached(cached);
    }
    // Fortschreiben nur in derselben Sprache und im heutigen Format.
    let previous = (current && cache_lang == lang).then(|| cache.get("brief").and_then(Briefing::from_json)).flatten();
    let title_part = title::instruction(lang, &TitleState::from_cache(&cache), &title::recent_areas(dir, now));
    let prompts = title::typed_prompts(&records);
    SummaryPlan::Generate { prompt: briefing::prompt(lang, &title_part, previous.as_ref(), &digest), size, cached, prompts }
}

/// Antwort von `claude` übernehmen (`None` = Aufruf gescheitert). Trifft sie das Format
/// nicht, bleibt der alte Cache-Wert, und der Fehlschlag wird gezählt (`try_fails`,
/// `try_ts`). Ersetzt nur die Summary-Felder; geliefert wird die Kurzform für den Hover.
pub fn finish_summary(
    dir: &Path,
    session_id: &str,
    output: Option<&str>,
    size: u64,
    lang: &str,
    now: f64,
    cached: Option<String>,
) -> Option<String> {
    let Some(brief) = briefing::parse(output.unwrap_or("")) else {
        let fails = read_cache(dir, session_id).and_then(|c| c.get("try_fails").and_then(Value::as_u64)).unwrap_or(0);
        let _ = merge_cache(dir, session_id, vec![("try_fails", (fails + 1).into()), ("try_ts", now.into())]);
        return cached;
    };
    let summary = brief.short(lang);
    let _ = merge_cache(
        dir,
        session_id,
        vec![
            ("summary", summary.clone().into()),
            ("brief", brief.to_json()),
            ("brief_v", BRIEF_VERSION.into()),
            ("size", size.into()),
            ("ts", now.into()),
            ("lang", lang.into()),
            ("try_fails", 0.into()),
        ],
    );
    Some(summary)
}

/// Titel-Vorschlag aus der Antwort durch die Bremse (`title::decide`) schicken und den
/// Stand speichern. Liefert den Titel, wenn er neu ist. Er trägt seinen Bereich in die
/// Bereichsliste ein und steht mit Zeitpunkt in `title_history`.
pub fn finish_title(dir: &Path, session_id: &str, output: Option<&str>, prompts: usize, now: f64, rules: TitleRules) -> Option<String> {
    let cache = read_cache(dir, session_id).unwrap_or_default();
    let old = TitleState::from_cache(&cache);
    let proposal = output.and_then(briefing::parse_title).and_then(|t| title::clean(&t));
    let new = title::decide(&old, proposal.as_deref(), prompts, rules);
    if new == old {
        return None;
    }
    let changed = new.title != old.title;
    let mut fields = new.fields();
    if changed {
        let mut history = cache.get("title_history").and_then(Value::as_array).cloned().unwrap_or_default();
        history.push(json!({"title": new.title, "prompts": prompts, "ts": now}));
        let extra = history.len().saturating_sub(TITLE_HISTORY_MAX);
        fields.push(("title_history", history.split_off(extra).into()));
        title::remember_area(dir, &new.title, now);
    }
    let _ = merge_cache(dir, session_id, fields);
    changed.then_some(new.title)
}

/// So viele frühere Titel merkt sich der Cache.
const TITLE_HISTORY_MAX: usize = 20;

/// Der geltende Titel des Decks.
pub fn deck_title(dir: &Path, session_id: &str) -> Option<String> {
    let title = text_field(&read_cache(dir, session_id)?, "title");
    Some(title.trim().to_string()).filter(|t| !t.is_empty())
}

/// Cache-Dateien längst geschlossener Sessions entfernen (best effort, beim Start).
pub fn prune(dir: &Path, max_age_days: f64, now: std::time::SystemTime) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    let max_age = std::time::Duration::from_secs_f64(max_age_days * 86_400.0);
    for e in rd.flatten() {
        let p = e.path();
        if p.extension().is_some_and(|x| x == "json")
            && let Some(m) = mtime(&p)
            && now.duration_since(m).is_ok_and(|age| age > max_age)
        {
            let _ = fs::remove_file(&p);
        }
    }
}
