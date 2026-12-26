//! Was sich seit dem letzten Blick geändert hat: Zustandsdateien, Transcripts,
//! git-Branches, Repos. Reine Dateiarbeit, die Verbindung kennt nur [`super::feed`].

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use deck_core::claude::usage_live;
use deck_core::field::text;
use deck_core::git_head::parse_gitdir;
use deck_core::remote::accounts::ServerAccount;
use deck_core::remote::proto::{Live, STATE_FILES, ToDeck};

use super::{Dirs, accounts, workers};
use super::session::load_spec;

/// Größtes Stück eines Transcripts je Nachricht.
const CHUNK: u64 = 512 * 1024;
/// Eine einzelne Zeile darüber (eingefügte Bilder) kommt am Stück.
const LINE_MAX: u64 = 64 * 1024 * 1024;

#[derive(Default)]
pub struct Watch {
    pub deck: String,
    pub repos_root: String,
    /// Die Konten des Laptops, sobald er sie geschickt hat.
    pub accounts: Vec<ServerAccount>,
    /// `<name>/<file>` → Stempel, wie das Deck ihn hat.
    pub files: BTreeMap<String, String>,
    /// Transcript → schon gesendete Bytes.
    pub logs: BTreeMap<String, u64>,
    slots: BTreeMap<String, String>,
    /// Sitzung → (Session, Transcript, Ordner des Agenten).
    seen: BTreeMap<String, Seen>,
    /// In diesem Lauf gelesene Dateien: nach einem Wiederverbinden hat das Deck sie schon,
    /// aber hier weiß noch niemand, was darin steht.
    read: BTreeSet<String>,
    heads: BTreeMap<String, String>,
    repos: Option<Vec<String>>,
    /// Datei mit einem Verbrauch → Stempel beim letzten Senden.
    usage: BTreeMap<PathBuf, String>,
}

#[derive(Default, Clone)]
struct Seen {
    session_id: String,
    transcript: String,
    dirs: BTreeSet<String>,
}

fn stamp(p: &Path) -> Option<String> {
    let m = fs::metadata(p).ok().filter(|m| m.is_file())?;
    let t = m.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_nanos();
    Some(format!("{t:x}-{}", m.len()))
}

/// Ganze Zeilen ab `off`: höchstens [`CHUNK`], es sei denn, eine Zeile ist länger.
/// Ungültiges UTF-8 wird Byte für Byte ersetzt, damit die Position stimmt.
fn lines_from(p: &Path, off: u64) -> Option<String> {
    let mut f = fs::File::open(p).ok()?;
    let mut size = CHUNK;
    loop {
        f.seek(SeekFrom::Start(off)).ok()?;
        let mut buf = Vec::new();
        f.by_ref().take(size).read_to_end(&mut buf).ok()?;
        if let Some(end) = buf.iter().rposition(|b| *b == b'\n') {
            buf.truncate(end + 1);
            return Some(to_text(buf));
        }
        if (buf.len() as u64) < size || size >= LINE_MAX {
            return None;
        }
        size *= 4;
    }
}

fn to_text(mut buf: Vec<u8>) -> String {
    loop {
        match String::from_utf8(buf) {
            Ok(s) => return s,
            Err(e) => {
                let at = e.utf8_error().valid_up_to();
                buf = e.into_bytes();
                buf[at] = b'?';
            }
        }
    }
}

/// Wurzel des Repos um `dir` und ihr `HEAD`.
fn head_of(dir: &Path) -> Option<(PathBuf, String)> {
    let top = dir.ancestors().find(|d| d.join(".git").exists())?;
    let git = top.join(".git");
    let git = if git.is_file() { parse_gitdir(&fs::read_to_string(&git).ok()?, top)? } else { git };
    Some((top.to_path_buf(), fs::read_to_string(git.join("HEAD")).ok()?))
}

impl Watch {
    /// `files` und `logs`: was das Deck schon hat.
    pub fn new(deck: String, repos_root: String, files: BTreeMap<String, String>, logs: BTreeMap<String, u64>) -> Watch {
        Watch { deck, repos_root, files, logs, ..Default::default() }
    }

    fn slot(&mut self, dirs: &Dirs, name: &str) -> Option<String> {
        if !self.slots.contains_key(name) {
            self.slots.insert(name.to_string(), load_spec(dirs, name)?.slot);
        }
        self.slots.get(name).cloned()
    }

    /// Alles, was das Deck von dieser Sitzung hat, gilt als vergessen.
    pub fn resend(&mut self, name: &str) {
        let prefix = format!("{name}/");
        self.files.retain(|k, _| !k.starts_with(&prefix));
    }

    /// Geänderte, neue und verschwundene Zustandsdateien aller Sitzungen.
    pub fn states(&mut self, dirs: &Dirs) -> Vec<ToDeck> {
        let mut out = Vec::new();
        let names = dirs.names(&self.deck);
        self.seen.retain(|n, _| names.contains(n));
        for name in &names {
            let Some(slot) = self.slot(dirs, name) else { continue };
            for file in STATE_FILES {
                let path = dirs.state(name).join(format!("{slot}.{file}"));
                let key = format!("{name}/{file}");
                let now = stamp(&path);
                if now.as_ref() == self.files.get(&key) {
                    if now.is_some() && self.read.insert(key) {
                        self.learn(name, file, &dirs.shared_paths(&fs::read_to_string(&path).unwrap_or_default()));
                    }
                    continue;
                }
                let Some(now) = now else {
                    self.files.remove(&key);
                    out.push(ToDeck::Gone { name: name.clone(), file: file.into() });
                    continue;
                };
                let Ok(text) = fs::read_to_string(&path).map(|t| dirs.shared_paths(&t)) else { continue };
                self.learn(name, file, &text);
                self.read.insert(key.clone());
                self.files.insert(key, now.clone());
                out.push(ToDeck::File { name: name.clone(), file: file.into(), stamp: now, text });
            }
        }
        out
    }

    fn learn(&mut self, name: &str, file: &str, state: &str) {
        if file == "worktree" {
            self.seen.entry(name.to_string()).or_default().dirs.insert(state.trim().to_string());
        }
        if file != "json" {
            return;
        }
        let Ok(v) = serde_json::from_str::<serde_json::Value>(state) else { return };
        let field = |k: &str| text(v.get(k)).unwrap_or_default().to_string();
        let s = self.seen.entry(name.to_string()).or_default();
        s.session_id = field("session_id");
        s.transcript = field("transcript");
        let cwd = field("cwd");
        if !cwd.is_empty() {
            s.dirs.insert(cwd);
        }
    }

    /// Neue Zeilen der Transcripts, auch die der Unteragenten. Je Datei ein Stück; `true`,
    /// wenn noch mehr wartet.
    pub fn logs(&mut self) -> (Vec<ToDeck>, bool) {
        let mut paths = Vec::new();
        for s in self.seen.values().filter(|s| !s.transcript.is_empty()) {
            let main = PathBuf::from(&s.transcript);
            let agents = main.with_extension("").join("subagents");
            paths.push(main);
            paths.extend(fs::read_dir(agents).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "jsonl")));
        }
        let (mut out, mut more) = (Vec::new(), false);
        for p in paths {
            let Ok(len) = fs::metadata(&p).map(|m| m.len()) else { continue };
            let key = p.to_string_lossy().into_owned();
            let mut off = self.logs.get(&key).copied().unwrap_or(0);
            if len < off {
                off = 0;
            }
            if len == off {
                continue;
            }
            let Some(text) = lines_from(&p, off) else { continue };
            let next = off + text.len() as u64;
            more |= next < len;
            self.logs.insert(key.clone(), next);
            out.push(ToDeck::Log { path: key, off, text });
        }
        (out, more)
    }

    pub fn heads(&mut self) -> Vec<ToDeck> {
        let dirs: BTreeSet<String> = self.seen.values().flat_map(|s| s.dirs.iter().cloned()).collect();
        let now: BTreeMap<String, String> =
            dirs.iter().filter_map(|d| head_of(Path::new(d))).map(|(top, head)| (top.to_string_lossy().into_owned(), head)).collect();
        let mut out: Vec<ToDeck> = Vec::new();
        for (dir, head) in &now {
            if self.heads.get(dir) != Some(head) {
                out.push(ToDeck::Head { dir: dir.clone(), head: head.clone() });
            }
        }
        out.extend(self.heads.keys().filter(|d| !now.contains_key(*d)).map(|d| ToDeck::Head { dir: d.clone(), head: String::new() }));
        self.heads = now;
        out
    }

    pub fn repos(&mut self) -> Option<ToDeck> {
        let mut dirs: Vec<String> = fs::read_dir(&self.repos_root)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().join(".git").exists())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        dirs.sort();
        if self.repos.as_ref() == Some(&dirs) {
            return None;
        }
        self.repos = Some(dirs.clone());
        Some(ToDeck::Repos { root: self.repos_root.clone(), dirs })
    }

    /// Die laufenden Sitzungen dieses Decks; `running` = Namen aus `tmux`.
    pub fn live(&self, dirs: &Dirs, running: &[String]) -> Vec<Live> {
        let prefix = format!("{}-", self.deck);
        let sid = |n: &String| self.seen.get(n).map(|s| s.session_id.clone()).unwrap_or_default();
        running
            .iter()
            .filter(|n| n.starts_with(&prefix))
            .map(|n| Live { name: n.clone(), session_id: sid(n), account: self.account(dirs, n) })
            .collect()
    }

    fn account(&self, dirs: &Dirs, name: &str) -> Option<String> {
        accounts::account_of(dirs, &self.accounts, &load_spec(dirs, name)?)
    }

    /// Verbrauch, den Statuszeilen und Arbeiter seit dem letzten Blick schrieben.
    pub fn usage(&mut self, dirs: &Dirs) -> Vec<ToDeck> {
        if self.accounts.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        let chats = dirs.names(&self.deck).into_iter().map(|n| (dirs.state(&n), Some(n)));
        for (folder, name) in chats.chain([(workers::root(dirs, &self.deck), None)]) {
            for e in fs::read_dir(folder.join(usage_live::DIR_NAME)).into_iter().flatten().flatten() {
                let path = e.path();
                let Some(now) = stamp(&path).filter(|_| path.extension().is_some_and(|x| x == "json")) else { continue };
                if self.usage.get(&path) == Some(&now) {
                    continue;
                }
                // Eine Sitzung ohne Kontoangabe schreibt immer unter `main`, wem die
                // Anmeldung auf dem Server auch gehört.
                let id = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                let own = Some(id).filter(|id| self.accounts.iter().any(|a| a.id == *id));
                let account = match name.as_ref().map(|n| load_spec(dirs, n)) {
                    None => own,
                    Some(Some(s)) if s.account.is_some() => own,
                    Some(Some(s)) => accounts::account_of(dirs, &self.accounts, &s),
                    Some(None) => None,
                };
                let Ok(text) = fs::read_to_string(&path) else { continue };
                self.usage.insert(path, now);
                out.extend(account.map(|account| ToDeck::Usage { account, text }));
            }
        }
        out
    }
}
