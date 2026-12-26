//! Der Abgleich mit dem Server vom Laptop aus (`deck_core::remote::sync`).
//!
//! * [`engine`]: wann abgeglichen wird; ein Thread neben der Verbindung.
//! * [`files`]: was hier dazugehört und wohin es dort kommt.
//! * [`projects`]: Repos, Arbeit vom Laptop auf Anfrage, Arbeit vom Server zurück.
//! * [`store`]: der letzte gemeinsame Stand und was dabei ersetzt wurde.
//! * [`tunnels`]: Ports des Servers auf dem Laptop.

pub mod engine;
pub mod files;
pub mod projects;
pub mod store;
pub mod tunnels;

use std::collections::{BTreeMap, BTreeSet};

use deck_core::remote::sync::settings::carried;
use deck_core::remote::sync::{Done, Look, Put, PutFile, Seen, Step, Way, hash, step};
use serde_json::{Map, Value};

use files::{Layout, write_checked};
use store::Store;

const TOTAL_MAX: usize = 64 * 1024 * 1024;
/// So viele Erinnerungen dürfen auf einmal verschwinden, ohne dass jemand gefragt wird; darüber
/// höchstens die Hälfte. Mehr sieht nach einem Fehler aus, nicht nach Aufräumen.
const FEW: usize = 10;
pub const TOO_MANY: &str = "REMOTE_SYNC_TOO_MANY_DELETIONS";

pub trait Far {
    fn look(&self, ask: &Look) -> Result<Seen, String>;
    /// `bytes` zu [`Put::files`], in derselben Reihenfolge.
    fn put(&self, put: &Put, bytes: Vec<Vec<u8>>) -> Result<Done, String>;
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Report {
    /// Geändert auf dem Server, geändert hier.
    pub there: usize,
    pub here: usize,
    /// Hooks, die auf dem Laptop bleiben.
    pub left: Vec<String>,
}

/// Die Einstellungen für den Server und die Hooks, die hier bleiben.
type Settings = (Option<Map<String, Value>>, Vec<String>);

fn settings(l: &Layout) -> Result<Settings, String> {
    let text = match std::fs::read_to_string(l.claude_dir.join("settings.json")) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok((None, Vec::new())),
        Err(e) => return Err(format!("REMOTE_SYNC_UNREADABLE: settings.json ({:?})", e.kind())),
    };
    let Ok(Value::Object(m)) = serde_json::from_str(text.trim_start_matches('\u{feff}')) else { return Err("REMOTE_SYNC_UNREADABLE: settings.json".into()) };
    let c = carried(&m, &l.home, &l.remote.home);
    Ok((Some(c.settings), c.left))
}

struct Send {
    put: Put,
    bytes: Vec<Vec<u8>>,
    /// Nach Erfolg der gemeinsame Stand: Pfad → Inhalt, `None` = es gibt sie nicht mehr.
    agreed: Vec<(String, Option<Vec<u8>>)>,
}

impl Send {
    fn file(&mut self, path: &str, expect: Option<&String>, save: bool, bytes: Option<Vec<u8>>) {
        self.put.files.push(PutFile { path: path.into(), expect: expect.cloned(), save, remove: bytes.is_none() });
        self.bytes.push(bytes.clone().unwrap_or_default());
        self.agreed.push((path.into(), bytes));
    }
}

/// Die Liste der Erinnerungen, je Projekt eine.
const INDEX: &str = "MEMORY.md";

/// Zwei Listen, die sich zum ersten Mal sehen: der Laptop führt, dazu kommen nur die Zeilen zu
/// Erinnerungen, die es bloß dort gibt. Sonst fände Claude sie nicht mehr.
fn first_meeting(path: &str, mine: &[u8], theirs: &[u8], there: &BTreeMap<String, String>) -> Vec<u8> {
    let mut out = String::from_utf8_lossy(mine).into_owned();
    let Some(dir) = path.strip_suffix(INDEX) else { return mine.to_vec() };
    for line in String::from_utf8_lossy(theirs).lines() {
        let Some(name) = line.split_once("](").and_then(|(_, r)| r.split_once(')')).map(|(n, _)| n) else { continue };
        if there.contains_key(&format!("{dir}{name}")) && !out.contains(&format!("]({name})")) {
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
            out.push_str(line);
            out.push('\n');
        }
    }
    out.into_bytes()
}

/// Ein Abgleich. `force`: auch wenn dabei viele Erinnerungen verschwinden.
pub fn run(far: &dyn Far, l: &Layout, store: &mut Store, force: bool) -> Result<Report, String> {
    let (now, left) = settings(l)?;
    let here = l.collect(&left)?;
    let base = store.base().clone();
    let paths: BTreeSet<&String> = here.iter().filter(|(_, f)| f.way == Way::Laptop).map(|(p, _)| p).chain(base.keys().filter(|p| l.memory(p).is_none())).collect();
    let seen = far.look(&Look { paths: paths.into_iter().cloned().collect(), memories: true, read: Vec::new() })?;

    let mut steps: BTreeMap<&String, (Way, Step)> = BTreeMap::new();
    for p in here.keys().chain(seen.files.keys()).chain(base.keys()) {
        if l.linked(p) {
            steps.insert(p, (Way::Both, Step::Forget));
            continue;
        }
        let way = if l.memory(p).is_some() { Way::Both } else { Way::Laptop };
        // Eine Erinnerung von dort, deren Name hier nicht geht, bleibt dort.
        if way == Way::Laptop && !here.contains_key(p) && !base.contains_key(p) {
            continue;
        }
        let (mine, theirs, common) = (here.get(p).map(|f| f.hash.as_str()), seen.files.get(p).map(String::as_str), base.get(p).map(String::as_str));
        let what = match step(way, mine, theirs, common) {
            Step::Push if p.ends_with(INDEX) && common.is_none() && theirs.is_some() => Step::Merge,
            s => s,
        };
        steps.insert(p, (way, what));
    }
    let known = base.keys().filter(|p| l.memory(p).is_some()).count();
    let gone = steps.values().filter(|(w, s)| *w == Way::Both && matches!(s, Step::RemoveHere | Step::RemoveThere)).count();
    if !force && gone > FEW.max(known / 2) {
        return Err(format!("{TOO_MANY}: {gone}"));
    }

    let read: Vec<String> = steps.iter().filter(|(_, (_, s))| matches!(s, Step::Pull | Step::Merge)).map(|(p, _)| (*p).clone()).collect();
    let texts = if read.is_empty() { BTreeMap::new() } else { far.look(&Look { read, ..Look::default() })?.texts };

    let mut out = Send { put: Put::default(), bytes: Vec::new(), agreed: Vec::new() };
    let mut report = Report { left, ..Report::default() };
    for (path, (_, s)) in &steps {
        let (mine, theirs, common) = (here.get(*path), seen.files.get(*path), base.get(*path));
        let text = || texts.get(*path).filter(|t| Some(&hash(t.as_bytes())) == theirs).map(|t| t.as_bytes().to_vec());
        let file = l.memory(path);
        match s {
            Step::Same => store.agree(path, mine.map(|f| f.bytes.as_slice()))?,
            Step::Forget => store.agree(path, None)?,
            Step::Push => out.file(path, theirs, theirs.is_some() && theirs != common, mine.map(|f| f.bytes.clone())),
            Step::RemoveThere => out.file(path, theirs, true, None),
            Step::Pull => {
                // Fehlt der Text, hat er sich dort gerade geändert: beim nächsten Mal.
                if let (Some(t), Some(file)) = (text(), file)
                    && write_checked(&file, mine.map(|f| f.hash.as_str()), Some(&t), store)?
                {
                    store.agree(path, Some(&t))?;
                    report.here += 1;
                }
            }
            Step::RemoveHere => {
                if let Some(file) = file
                    && write_checked(&file, mine.map(|f| f.hash.as_str()), None, store)?
                {
                    store.agree(path, None)?;
                    report.here += 1;
                }
            }
            Step::Merge => {
                if let (Some(t), Some(file), Some(m)) = (text(), file, mine) {
                    let both = if common.is_some() { store.merge(path, &m.bytes, &t)? } else { first_meeting(path, &m.bytes, &t, &seen.files) };
                    if both == m.bytes || write_checked(&file, Some(&m.hash), Some(&both), store)? {
                        report.here += usize::from(both != m.bytes);
                        out.file(path, theirs, true, Some(both));
                    }
                }
            }
        }
    }
    if out.bytes.iter().map(Vec::len).sum::<usize>() > TOTAL_MAX {
        return Err("REMOTE_SYNC_TOO_BIG".into());
    }
    let settings_news = now.is_some() && now != store.settings();
    if !out.put.files.is_empty() || settings_news {
        out.put.settings.clone_from(&now);
        let done = far.put(&out.put, out.bytes)?;
        for (path, bytes) in out.agreed.iter().filter(|(p, _)| !done.skipped.contains(p)) {
            store.agree(path, bytes.as_deref())?;
            report.there += 1;
        }
        store.note_settings(now)?;
    }
    store.save()?;
    Ok(report)
}
