//! Der Abgleich zwischen Laptop und Server: damit ein Chat dort dieselben Regeln, Skills,
//! Einstellungen und Erinnerungen hat wie hier.
//!
//! Der Laptop führt ([`Way::Laptop`]), nur Erinnerungen gehen in beide Richtungen
//! ([`Way::Both`]). Verglichen werden Prüfsummen von hier, von dort und vom letzten
//! gemeinsamen Stand; [`step`] entscheidet je Datei. Kopiert wird nur, was ausdrücklich auf
//! der Liste steht: im selben Ordner liegen Anmeldungen und oft auch Schlüssel.
//!
//! * [`ask`]: was ein Chat auf dem Server vom Laptop holen kann (`deck-laptop`).
//! * [`note`]: was Claude auf dem Server über seine Umgebung wissen muss.
//! * [`settings`]: welche Einstellungen und Hooks unter Linux Sinn haben.

pub mod ask;
pub mod note;
pub mod settings;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::Remote;
use crate::claude::summarize::enc_cwd;

/// Schalter in `deck_settings.json`; fehlt = an.
pub const SYNC: &str = "remote_sync";
/// Weitere Ordner unter dem Repos-Ordner ohne git, die der Laptop hinschickt.
pub const FOLDERS: &str = "remote_sync_folders";
/// Vor der Antwort des Servers auf stdout.
pub const ANSWER: &str = "agentdeck:sync=";
/// Angaben im `tar` von `deck-server sync-put`; die Dateien heißen wie ihre Nummer.
pub const PUT: &str = "put.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    Both,
    Laptop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Same,
    Push,
    Pull,
    RemoveThere,
    RemoveHere,
    Merge,
    /// Auf dem Server eigenständig geworden: dort lassen und nicht mehr führen.
    Forget,
}

/// Was mit einer Datei zu tun ist. `base` = letzter gemeinsamer Stand.
pub fn step(way: Way, here: Option<&str>, there: Option<&str>, base: Option<&str>) -> Step {
    if here == there {
        return Step::Same;
    }
    match (way, here, there) {
        (Way::Laptop, Some(_), _) => Step::Push,
        (Way::Laptop, None, _) if there == base => Step::RemoveThere,
        (Way::Laptop, None, _) => Step::Forget,
        (Way::Both, None, Some(_)) if there == base => Step::RemoveThere,
        (Way::Both, Some(_), None) if here == base => Step::RemoveHere,
        (Way::Both, None, _) => Step::Pull,
        (Way::Both, _, None) => Step::Push,
        // Zum ersten Mal: der Laptop führt, die Fassung von dort wird aufgehoben.
        (Way::Both, ..) if base.is_none() || there == base => Step::Push,
        (Way::Both, ..) if here == base => Step::Pull,
        (Way::Both, ..) => Step::Merge,
    }
}

/// Text ohne `\r`: mit ihm läuft kein Skript unter Linux, und beide Seiten verglichen sich falsch.
pub fn clean(bytes: Vec<u8>) -> Vec<u8> {
    if bytes.contains(&0) || !bytes.contains(&b'\r') {
        return bytes;
    }
    let mut out = Vec::with_capacity(bytes.len());
    for (i, b) in bytes.iter().enumerate() {
        if *b != b'\r' || bytes.get(i + 1) != Some(&b'\n') {
            out.push(*b);
        }
    }
    out
}

/// Prüfsumme (FNV-1a) mit Länge: erkennt Änderungen, keine Angreifer.
pub fn hash(bytes: &[u8]) -> String {
    let h = bytes.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3));
    format!("{h:016x}-{}", bytes.len())
}

/// Größte Datei, die abgeglichen wird.
pub const FILE_MAX: u64 = 2 * 1024 * 1024;

/// Zählt die Datei in einem Ordner `memory` als Erinnerung? Keine halb geschriebenen.
pub fn is_memory(name: &str, len: u64) -> bool {
    len <= FILE_MAX && !name.starts_with('.') && !name.ends_with(".tmp") && !name.ends_with(".before-agent-deck")
}

/// Frage an den Server; alle Pfade absolut.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Look {
    pub paths: Vec<String>,
    /// Auch alle Erinnerungen nennen.
    pub memories: bool,
    /// Von diesen den Text mitschicken.
    #[serde(default)]
    pub read: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Seen {
    /// Pfad → Prüfsumme; was fehlt, gibt es dort nicht.
    pub files: BTreeMap<String, String>,
    #[serde(default)]
    pub texts: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PutFile {
    pub path: String,
    /// Der Stand, den der Laptop gesehen hat. Steht dort inzwischen etwas anderes, bleibt es.
    pub expect: Option<String>,
    /// Was dort liegt, vorher aufheben.
    pub save: bool,
    pub remove: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Put {
    pub files: Vec<PutFile>,
    /// Einstellungen des Laptops für `~/.claude/settings.json`; `None` = nicht anfassen.
    #[serde(default)]
    pub settings: Option<Map<String, Value>>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Done {
    /// Inzwischen dort geändert: beim nächsten Mal.
    pub skipped: Vec<String>,
}

/// Ein Plugin, das auch auf dem Server da sein soll.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Plugins {
    /// Name des Marktplatzes → Quelle für `claude plugin marketplace add`.
    pub markets: BTreeMap<String, String>,
    /// `name@markt`
    pub wanted: Vec<String>,
}

/// Wo Erinnerungen liegen: sie hängen am Pfad des Projekts, und der heißt dort anders.
#[derive(Debug, Clone)]
pub struct Projects {
    here: String,
    there: String,
    /// `…/.claude/projects` auf dem Server.
    root: String,
}

const MEMORY: &str = "memory";

impl Projects {
    pub fn new(local_root: &str, remote: &Remote) -> Projects {
        Projects { here: enc_cwd(local_root.trim_end_matches(['\\', '/'])), there: enc_cwd(&remote.repos_root), root: format!("{}/.claude/projects", remote.home) }
    }

    fn renamed(name: &str, from: &str, to: &str) -> Option<String> {
        let head = name.get(..from.len()).filter(|h| !from.is_empty() && h.eq_ignore_ascii_case(from))?;
        let rest = &name[head.len()..];
        (rest.is_empty() || rest.starts_with('-')).then(|| format!("{to}{rest}"))
    }

    /// Ordner eines Projekts → derselbe auf dem Server. Was nicht unter dem Repos-Ordner
    /// liegt, behält seinen Namen: so findet ihn, wer ihn in seinen Regeln nennt.
    pub fn to_server(&self, name: &str) -> String {
        Self::renamed(name, &self.here, &self.there).unwrap_or_else(|| name.to_string())
    }

    pub fn memory_there(&self, name: &str, file: &str) -> String {
        format!("{}/{}/{MEMORY}/{file}", self.root, self.to_server(name))
    }

    /// Eine Erinnerung vom Server → (Projekt, Pfad darin) auf dem Laptop. `None`: keine, oder
    /// ein Name, den Windows nicht annimmt.
    pub fn memory_here(&self, path: &str) -> Option<(String, String)> {
        let (name, file) = path.strip_prefix(&self.root)?.strip_prefix('/')?.split_once('/')?;
        let file = file.strip_prefix(MEMORY)?.strip_prefix('/')?;
        let ok = |p: &str| p.split('/').all(|c| !c.is_empty() && super::escape(c) == c && c != "." && c != "..");
        (ok(name) && ok(file)).then(|| (Self::renamed(name, &self.there, &self.here).unwrap_or_else(|| name.to_string()), file.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_change_reaches_the_other_side_and_none_is_lost() {
        let both = |h, t, b| step(Way::Both, h, t, b);
        let (a, x, y) = (Some("a"), Some("x"), Some("y"));
        assert_eq!(both(a, a, None), Step::Same);
        assert_eq!((both(x, a, a), both(a, x, a), both(x, y, a)), (Step::Push, Step::Pull, Step::Merge));
        assert_eq!((both(None, a, a), both(a, None, a)), (Step::RemoveThere, Step::RemoveHere));
        assert_eq!((both(None, x, a), both(x, None, a)), (Step::Pull, Step::Push), "geändert gewinnt gegen gelöscht");
        assert_eq!((both(None, x, None), both(x, None, None), both(x, y, None)), (Step::Pull, Step::Push, Step::Push));
    }

    #[test]
    fn rules_follow_the_laptop_but_foreign_files_there_stay() {
        let l = |h, t, b| step(Way::Laptop, h, t, b);
        let (a, x) = (Some("a"), Some("x"));
        assert_eq!((l(a, x, None), l(a, None, a), l(a, x, x)), (Step::Push, Step::Push, Step::Push));
        assert_eq!((l(None, a, a), l(None, x, a), l(None, x, None)), (Step::RemoveThere, Step::Forget, Step::Forget));
    }

    #[test]
    fn windows_line_ends_make_no_difference_and_binaries_stay() {
        assert_eq!(hash(&clean(b"a\r\nb\r\n".to_vec())), hash(b"a\nb\n"));
        assert_eq!(clean(b"a\rb".to_vec()), b"a\rb");
        assert_eq!(clean(vec![0, 13, 10]), [0, 13, 10]);
    }

    #[test]
    fn a_memory_finds_its_project_on_both_sides() {
        let r = Remote { repos_root: "/home/dev/repos".into(), home: "/home/dev".into(), ..Default::default() };
        let p = Projects::new(r"C:\Users\x\Repos\", &r);
        assert_eq!(p.memory_there("c--Users-x-Repos-api", "MEMORY.md"), "/home/dev/.claude/projects/-home-dev-repos-api/memory/MEMORY.md");
        assert_eq!(p.memory_here("/home/dev/.claude/projects/-home-dev-repos-api/memory/a/b.md"), Some(("C--Users-x-Repos-api".into(), "a/b.md".into())));
        assert_eq!(p.to_server("C--Users-x-Reposity"), "C--Users-x-Reposity");
        assert_eq!(p.to_server("C--Users-x-Desktop-tool"), "C--Users-x-Desktop-tool");
        for bad in ["/home/dev/.claude/settings.json", "/home/dev/.claude/projects/a/memory/../x", "/home/dev/.claude/projects/a/memory/x:y", "/home/dev/.claude/projects/a/b.jsonl"] {
            assert_eq!(p.memory_here(bad), None, "{bad}");
        }
    }
}
