//! Zustandsdateien der Slots lesen und schreiben.
//!
//! Jeder Agent meldet seinen Zustand über den report-Hook in eine kleine JSON-Datei
//! (`state\<slot>.json`), die App liest den Ordner im Poll-Takt. Dateibasiert, robust,
//! keine Sockets. Das Format ist ein VERTRAG zwischen zwei Prozessen und wird darum
//! bewusst locker gehalten (`serde_json::Map`): ein neues Feld im Hook darf die App nicht
//! brechen, und Felder, die die App nicht kennt, müssen beim Zurückschreiben bleiben.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime};

use serde_json::{Map, Value};

use crate::api_stop::STOP_ERROR;
use crate::paths::{load_json, progress_path, save_json, state_path};
use crate::quiet_tile::SUBAGENTS;
use crate::text::{first_line, take_chars};

/// Ein Slot-Zustand, wie der report-Hook ihn schreibt.
pub type SlotState = Map<String, Value>;

/// Zustand atomar setzen. Vorhandene Zusatzfelder (mode, effort, prompt, session_id …)
/// bleiben erhalten: „als gelesen markieren“ (done → idle beim Anklicken) verliert die
/// letzte Frage nicht, sondern dreht nur Status und Zeitstempel.
pub fn write_state(dir: &Path, slot: &str, status: &str, now: f64) -> std::io::Result<()> {
    let path = state_path(dir, slot);
    let mut rec = match load_json(&path) {
        Some(Value::Object(m)) => m,
        _ => Map::new(),
    };
    rec.insert("slot".into(), slot.into());
    rec.insert("status".into(), status.into());
    rec.insert("ts".into(), now.into());
    save_json(&path, &Value::Object(rec))
}

/// Die Session geht in einem neuen claude weiter (`--resume`), und kein Hook meldet sie neu:
/// es steht an der Eingabezeile, also idle; eine ungelesene Antwort bleibt ungelesen. `sid` =
/// womit es weitergeht, nach einem Kontowechsel oft eine Kopie neben dem alten Transcript.
pub fn resumed(st: &mut SlotState, sid: Option<&str>, now: f64) {
    if let Some(sid) = sid.filter(|s| st.get("session_id").and_then(Value::as_str) != Some(s)) {
        // Auch auf Linux gelten beide Trenner: auf dem Laptop stehen hier Windows-Pfade.
        let copy = st.get("transcript").and_then(Value::as_str).and_then(|t| Some(format!("{}{sid}.jsonl", &t[..=t.rfind(['/', '\\'])?])));
        if let Some(t) = copy {
            st.insert("transcript".into(), t.into());
        }
        st.insert("session_id".into(), sid.into());
    }
    if st.get("status").and_then(Value::as_str) != Some("done") {
        st.insert("status".into(), "idle".into());
        st.insert("ts".into(), now.into());
    }
    st.remove(STOP_ERROR);
    st.remove(SUBAGENTS);
    st.insert("activity".into(), "".into());
}

/// Zustandsdatei eines Slots entfernen (beim Schließen eines Agenten). Sonst erbt ein
/// später wiederverwendeter Slot-Name (das Deck vergibt `<Fenster><max+1>`, recycelt
/// also den Namen des geschlossenen höchsten Agenten) Status und Modus der alten Datei.
/// Fehlt sie schon: still ok. Der angesagte Fortschritt (`<slot>.progress`) geht mit: er
/// gehört zur Arbeit des alten Agenten.
pub fn clear_state(dir: &Path, slot: &str) {
    let _ = fs::remove_file(state_path(dir, slot));
    let _ = fs::remove_file(progress_path(dir, slot));
}

/// Dateinamen im Ordner; fehlt er, gibt es noch keine Meldungen.
fn file_names(dir: &Path) -> Vec<String> {
    let Ok(rd) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> =
        rd.flatten().filter_map(|e| e.file_name().into_string().ok()).collect();
    names.sort();
    names
}

const LIVE_SUFFIX: &str = ".live.json";
const STATE_SUFFIX: &str = ".json";
const TICKET_SUFFIX: &str = ".ticket";
const WORKTREE_SUFFIX: &str = ".worktree";
const TICKET_MAX: usize = 60;
const WORKTREE_MAX: usize = 4096;

/// Was eine Datei des Zustandsordners meldet.
#[derive(Clone, Debug, PartialEq)]
enum Entry {
    State(SlotState),
    Live(SlotState),
    Ticket(String),
    Worktree(String),
}

type Parse = fn(&Path) -> Option<Entry>;

/// Welche Art Meldung der Dateiname verspricht. `.live.json` vor `.json`: sonst zählte
/// die Live-Datei als Zustand.
fn entry_kind(name: &str) -> Option<Parse> {
    if name.ends_with(LIVE_SUFFIX) {
        Some(|p| object(p).map(Entry::Live))
    } else if name.ends_with(STATE_SUFFIX) {
        Some(|p| object(p).map(Entry::State))
    } else if name.ends_with(TICKET_SUFFIX) {
        Some(|p| marker(p, TICKET_MAX).map(Entry::Ticket))
    } else if name.ends_with(WORKTREE_SUFFIX) {
        Some(|p| marker(p, WORKTREE_MAX).map(Entry::Worktree))
    } else {
        None
    }
}

/// Halb geschriebene oder kaputte Dateien zählen nicht.
fn object(path: &Path) -> Option<SlotState> {
    match load_json(path) {
        Some(Value::Object(d)) => Some(d),
        _ => None,
    }
}

/// Erste Zeile einer Klartext-Datei, auf `max` Zeichen gekürzt; leer zählt nicht.
fn marker(path: &Path, max: usize) -> Option<String> {
    let bytes = fs::read(path).ok()?;
    // Python liest strikt UTF-8; eine Datei, die das nicht ist, zählt nicht.
    let text = String::from_utf8(bytes).ok()?.replace("\r\n", "\n");
    let val = text.trim();
    (!val.is_empty()).then(|| take_chars(first_line(val), max).to_string())
}

/// Der Slot, zu dem ein Zustand gehört: das Feld `slot`, sonst der Dateiname.
fn state_key(name: &str, d: &SlotState) -> String {
    match d.get("slot").and_then(Value::as_str) {
        Some(s) => s.to_string(),
        None => name[..name.len() - STATE_SUFFIX.len()].to_string(),
    }
}

/// `{slot: zustand}` aus allen `<slot>.json`; `.live.json` zählt nicht. Halb geschriebene oder kaputte Dateien werden übersprungen.
pub fn read_all(dir: &Path) -> HashMap<String, SlotState> {
    let mut out = HashMap::new();
    for name in file_names(dir) {
        if !name.ends_with(STATE_SUFFIX) || name.ends_with(LIVE_SUFFIX) {
            continue;
        }
        if let Some(d) = object(&dir.join(&name)) {
            out.insert(state_key(&name, &d), d);
        }
    }
    out
}

/// Live-Werte der statusLine aus `<slot>.live.json`: `{slot: werte}`.
pub fn read_live(dir: &Path) -> HashMap<String, SlotState> {
    let mut out = HashMap::new();
    for name in file_names(dir) {
        if let Some(slot) = name.strip_suffix(LIVE_SUFFIX)
            && let Some(d) = object(&dir.join(&name))
        {
            out.insert(slot.to_string(), d);
        }
    }
    out
}

/// Die Zustandsdatei mit Modell und Effort, wie der Agent gerade läuft: aus der statusLine
/// (`model_id`, `effort`), die jede Änderung per `/model` und `/effort` sofort zeigt. Die
/// Hooks melden den Effort nicht bei jedem Ereignis, ihr Wert ist darum oft veraltet.
pub fn with_running_flags(state: Option<&SlotState>, live: Option<&SlotState>) -> Option<SlotState> {
    let live_text = |k: &str| live.and_then(|l| l.get(k)).and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty());
    let (model, effort) = (live_text("model_id"), live_text("effort"));
    if state.is_none() && model.is_none() && effort.is_none() {
        return None;
    }
    let mut out = state.cloned().unwrap_or_default();
    if let Some(m) = model {
        out.insert("model".into(), m.into());
    }
    if let Some(e) = effort {
        out.insert("effort".into(), e.into());
    }
    Some(out)
}

/// Erste Zeile jeder `<slot><suffix>`-Datei (Klartext), auf `max` Zeichen gekürzt.
fn read_markers(dir: &Path, suffix: &str, max: usize) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for name in file_names(dir) {
        let Some(slot) = name.strip_suffix(suffix) else { continue };
        if let Some(val) = marker(&dir.join(&name), max) {
            out.insert(slot.to_string(), val);
        }
    }
    out
}

/// Alles, was der Poll-Takt aus dem Zustandsordner braucht.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StateFiles {
    /// Wie [`read_all`].
    pub states: HashMap<String, SlotState>,
    /// Wie [`read_live`].
    pub live: HashMap<String, SlotState>,
    /// Wie [`read_found_tickets`].
    pub tickets: HashMap<String, String>,
    /// Wie [`read_found_worktrees`].
    pub worktrees: HashMap<String, String>,
}

/// Größe und Änderungszeit aus dem Ordnereintrag: gleich geblieben heißt dieselbe Datei.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stamp {
    len: u64,
    modified: SystemTime,
}

/// Eine eben geänderte Datei wird jeden Takt neu gelesen: zwei Meldungen gleicher Länge im
/// selben Uhrtakt tragen denselben Stempel, und eine halb geschriebene ist gleich fertig.
const SETTLE: Duration = Duration::from_secs(2);

/// Ohne lebende Shell (`<slot>.wtpid`) zählt eine so alte Meldung nicht mehr: der Agent ist
/// längst zu, und jede Datei kostet in jedem Takt.
const FORGET: Duration = Duration::from_secs(7 * 86_400);

/// Der Slot einer Zustands- oder Live-Datei (`A1.json`, `A1.live.json`).
fn slot_of(name: &str) -> Option<&str> {
    name.strip_suffix(LIVE_SUFFIX).or_else(|| name.strip_suffix(STATE_SUFFIX))
}

/// Der Zustandsordner für den Poll-Takt: geöffnet werden nur Dateien, deren Ordnereintrag
/// sich seit dem letzten Blick geändert hat. Im Ordner bleiben die Dateien längst
/// geschlossener Agenten liegen; sie jeden Takt neu zu lesen kostete mehr als alles
/// andere im Takt.
#[derive(Debug, Default)]
pub struct StateFolder {
    seen: HashMap<String, (Stamp, Option<Entry>)>,
}

impl StateFolder {
    /// Einmal hinschauen. Liefert dasselbe wie die vier `read_*`-Funktionen zusammen.
    pub fn read(&mut self, dir: &Path) -> StateFiles {
        let mut shells: HashSet<String> = HashSet::new();
        let mut listing: Vec<(String, Option<Stamp>, Parse)> = fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().into_string().ok()?;
                if let Some(slot) = name.strip_suffix(crate::wt::PID_SUFFIX) {
                    shells.insert(slot.to_string());
                }
                let parse = entry_kind(&name)?;
                let stamp = e.metadata().ok().and_then(|m| Some(Stamp { len: m.len(), modified: m.modified().ok()? }));
                Some((name, stamp, parse))
            })
            .collect();
        let now = SystemTime::now();
        listing.retain(|(name, stamp, _)| {
            let old = stamp.is_some_and(|s| now.duration_since(s.modified).is_ok_and(|age| age > FORGET));
            !old || slot_of(name).is_none_or(|slot| shells.contains(slot))
        });
        listing.sort_by(|a, b| a.0.cmp(&b.0));
        let mut seen = HashMap::with_capacity(listing.len());
        let mut out = StateFiles::default();
        for (name, stamp, parse) in listing {
            let entry = match (stamp, self.seen.remove(&name)) {
                (Some(s), Some((old, entry))) if s == old => entry,
                _ => parse(&dir.join(&name)),
            };
            if let Some(s) = stamp
                && now.duration_since(s.modified).is_ok_and(|age| age > SETTLE)
            {
                seen.insert(name.clone(), (s, entry.clone()));
            }
            match entry {
                Some(Entry::State(d)) => {
                    out.states.insert(state_key(&name, &d), d);
                }
                Some(Entry::Live(d)) => {
                    out.live.insert(name[..name.len() - LIVE_SUFFIX.len()].to_string(), d);
                }
                Some(Entry::Ticket(t)) => {
                    out.tickets.insert(name[..name.len() - TICKET_SUFFIX.len()].to_string(), t);
                }
                Some(Entry::Worktree(w)) => {
                    out.worktrees.insert(name[..name.len() - WORKTREE_SUFFIX.len()].to_string(), w);
                }
                None => {}
            }
        }
        self.seen = seen;
        out
    }
}

/// Vom Agenten gemeldete Ticket-IDs aus `<slot>.ticket` (erste Zeile, höchstens 60
/// Zeichen; die Karte kürzt zusätzlich).
pub fn read_found_tickets(dir: &Path) -> HashMap<String, String> {
    read_markers(dir, TICKET_SUFFIX, TICKET_MAX)
}

/// Gemeldete worktree-Pfade aus `<slot>.worktree` (erste Zeile, höchstens 4096 Zeichen;
/// Pfade dürfen Leerzeichen enthalten).
pub fn read_found_worktrees(dir: &Path) -> HashMap<String, String> {
    read_markers(dir, WORKTREE_SUFFIX, WORKTREE_MAX)
}
