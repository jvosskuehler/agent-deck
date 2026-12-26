//! Was vom Laptop zum Abgleich gehört. Nur aufgezählte Ordner: in `~/.claude` liegen auch
//! Anmeldungen, Verläufe und bei manchen Schlüssel als Textdatei.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use deck_core::paths::atomic_write;
use deck_core::remote::Remote;
use deck_core::remote::sync::{FILE_MAX, Projects, Way, clean, hash, is_memory, note};

use super::store::Store;

const FOLDERS: [&str; 5] = ["rules", "skills", "commands", "agents", "output-styles"];
/// Von hier nur Skripte: daneben liegen Protokolle und Notizen.
const SCRIPT_FOLDERS: [&str; 2] = ["hooks", "scripts"];
const SCRIPTS: [&str; 6] = ["py", "sh", "js", "mjs", "cjs", "ts"];
/// `synced` füllt Claude Code auf jedem Rechner selbst aus dem Konto.
const SKIPPED: [&str; 5] = [".git", "node_modules", "__pycache__", ".venv", "synced"];
const DEPTH: usize = 8;

#[derive(Debug, Clone, PartialEq)]
pub struct Mine {
    pub way: Way,
    pub bytes: Vec<u8>,
    pub hash: String,
}

/// Wo was liegt, hier und dort.
#[derive(Debug, Clone)]
pub struct Layout {
    pub claude_dir: PathBuf,
    /// Eigener Ordner (`C:\Users\…`).
    pub home: String,
    /// Repos-Ordner.
    pub local_root: String,
    pub remote: Remote,
    /// Weitere Ordner darunter (`sync::FOLDERS`).
    pub folders: Vec<String>,
    projects: Projects,
}

impl PartialEq for Layout {
    fn eq(&self, o: &Layout) -> bool {
        (&self.claude_dir, &self.home, &self.local_root, &self.remote, &self.folders) == (&o.claude_dir, &o.home, &o.local_root, &o.remote, &o.folders)
    }
}

fn failed(p: &Path, e: &io::Error) -> String {
    format!("REMOTE_SYNC_UNREADABLE: {} ({:?})", p.file_name().unwrap_or_default().to_string_lossy(), e.kind())
}

/// Der Inhalt eines Ordners; gibt es ihn nicht, nichts. Jeder andere Fehler bricht ab: sonst
/// gälten seine Dateien als gelöscht.
fn entries(dir: &Path) -> Result<Vec<fs::DirEntry>, String> {
    match fs::read_dir(dir) {
        Ok(all) => all.collect::<io::Result<Vec<_>>>().map_err(|e| failed(dir, &e)),
        Err(e) if matches!(e.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory) => Ok(Vec::new()),
        Err(e) => Err(failed(dir, &e)),
    }
}

/// Dateien unter `dir`: (Pfad, Weg darin mit `/`). Die oberste Ebene folgt Verknüpfungen
/// (Skills liegen oft so da), tiefer könnten sie kreisen.
fn walk(dir: &Path, way: &str, depth: usize, keep: &dyn Fn(&str, u64) -> bool, out: &mut Vec<(PathBuf, String)>) -> Result<(), String> {
    for e in entries(dir)? {
        let Some(name) = e.file_name().to_str().map(String::from) else { continue };
        let meta = if depth == 0 { fs::metadata(e.path()) } else { e.metadata() };
        // Eine Verknüpfung ins Leere.
        let Ok(m) = meta else { continue };
        let to = if way.is_empty() { name.clone() } else { format!("{way}/{name}") };
        if m.is_dir() && depth < DEPTH && !SKIPPED.contains(&name.as_str()) {
            walk(&e.path(), &to, depth + 1, keep, out)?;
        } else if m.is_file() && m.len() <= FILE_MAX && keep(&name, m.len()) {
            out.push((e.path(), to));
        }
    }
    Ok(())
}

impl Layout {
    pub fn new(claude_dir: PathBuf, home: String, local_root: String, remote: Remote, folders: Vec<String>) -> Layout {
        let projects = Projects::new(&local_root, &remote);
        Layout { claude_dir, home, local_root, remote, folders, projects }
    }

    /// Der Platz einer Erinnerung hier; `None` = der Pfad ist keine.
    pub fn memory(&self, path: &str) -> Option<PathBuf> {
        let (project, file) = self.projects.memory_here(path)?;
        let all = self.claude_dir.join("projects");
        Some(all.join(project).join("memory").join(file.replace('/', "\\")))
    }

    /// Der Ordner dieser Erinnerung ist hier nur eine Verknüpfung auf einen anderen: eine
    /// eigene Kopie auf dem Server darf nicht durch sie hindurch dorthin geraten.
    pub fn linked(&self, path: &str) -> bool {
        let Some((project, _)) = self.projects.memory_here(path) else { return false };
        let dir = self.claude_dir.join("projects").join(project);
        [dir.join("memory"), dir].iter().any(|d| fs::symlink_metadata(d).is_ok_and(|m| m.is_symlink()))
    }

    /// (Pfad hier, Pfad dort, Richtung).
    fn list(&self) -> Result<Vec<(PathBuf, String, Way)>, String> {
        let mut out = Vec::new();
        let there = format!("{}/.claude", self.remote.home);
        let any = |_: &str, _: u64| true;
        let script = |n: &str, _: u64| n.rsplit_once('.').is_some_and(|(_, e)| SCRIPTS.contains(&e.to_lowercase().as_str()));
        let mut add = |dir: PathBuf, to: String, keep: &dyn Fn(&str, u64) -> bool| -> Result<(), String> {
            let mut found = Vec::new();
            walk(&dir, "", 0, keep, &mut found)?;
            out.extend(found.into_iter().map(|(p, w)| (p, format!("{to}/{w}"), Way::Laptop)));
            Ok(())
        };
        let root = (!self.local_root.is_empty()).then(|| PathBuf::from(&self.local_root));
        for f in FOLDERS {
            add(self.claude_dir.join(f), format!("{there}/{f}"), &any)?;
            if let Some(r) = root.as_ref().filter(|_| f != "output-styles") {
                add(r.join(".claude").join(f), format!("{}/.claude/{f}", self.remote.repos_root), &any)?;
            }
        }
        for f in SCRIPT_FOLDERS {
            add(self.claude_dir.join(f), format!("{there}/{f}"), &script)?;
        }
        for f in &self.folders {
            if let (Some(r), Some(f)) = (&root, deck_core::remote::sync::ask::inside(f)) {
                add(r.join(&f), format!("{}/{f}", self.remote.repos_root), &any)?;
            }
        }
        let main = [(Some(self.claude_dir.join("CLAUDE.md")), format!("{there}/CLAUDE.md")), (root.map(|r| r.join("CLAUDE.md")), format!("{}/CLAUDE.md", self.remote.repos_root))];
        out.extend(main.into_iter().filter_map(|(p, to)| Some((p.filter(|p| p.is_file())?, to, Way::Laptop))));
        self.memories(&mut out)?;
        Ok(out)
    }

    fn memories(&self, out: &mut Vec<(PathBuf, String, Way)>) -> Result<(), String> {
        let mut taken = std::collections::BTreeSet::new();
        for e in entries(&self.claude_dir.join("projects"))? {
            let Some(name) = e.file_name().to_str().map(String::from) else { continue };
            let dir = e.path().join("memory");
            // Eine Verknüpfung zeigt auf einen Ordner, der selbst an der Reihe ist.
            let own = |p: &Path| fs::symlink_metadata(p).is_ok_and(|m| m.is_dir());
            if !own(&e.path()) || !own(&dir) {
                continue;
            }
            let mut found = Vec::new();
            walk(&dir, "", 1, &is_memory, &mut found)?;
            // Zwei Ordner für dasselbe Projekt (`c--…`, `C--…`) gibt es unter Windows nicht.
            if !found.is_empty() && taken.insert(self.projects.to_server(&name)) {
                out.extend(found.into_iter().map(|(p, w)| (p, self.projects.memory_there(&name, &w), Way::Both)));
            }
        }
        Ok(())
    }

    /// Alles, was dazugehört: Pfad auf dem Server → Inhalt. `left` für den Hinweis an Claude.
    pub fn collect(&self, left: &[String]) -> Result<BTreeMap<String, Mine>, String> {
        let mut out = BTreeMap::new();
        for (from, to, way) in self.list()? {
            let bytes = clean(fs::read(&from).map_err(|e| failed(&from, &e))?);
            // Reist als Text; etwas anderes ist keine Erinnerung.
            if way == Way::Laptop || std::str::from_utf8(&bytes).is_ok() && self.memory(&to).is_some() {
                out.insert(to, Mine { way, hash: hash(&bytes), bytes });
            }
        }
        let bytes = note::text(&self.home, &self.local_root, &self.remote, left).into_bytes();
        out.insert(format!("{}/.claude/rules/{}", self.remote.home, note::FILE), Mine { way: Way::Laptop, hash: hash(&bytes), bytes });
        Ok(out)
    }

    /// Ändert sich, sobald hier etwas anders ist; liest keine Inhalte.
    pub fn stamp(&self) -> Result<String, String> {
        let mut all: Vec<String> = self.list()?.into_iter().chain([(self.claude_dir.join("settings.json"), String::new(), Way::Laptop)]).map(|(p, to, _)| format!("{to}\0{}", file_stamp(&p))).collect();
        all.sort();
        Ok(hash(all.join("\n").as_bytes()))
    }
}

fn file_stamp(p: &Path) -> String {
    let Ok(m) = fs::metadata(p) else { return String::new() };
    let at = m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos());
    format!("{at:x}-{}", m.len())
}

/// Eine Erinnerung hier ändern, wenn sie noch ist, wie der Abgleich sie sah. Was dabei
/// verschwindet, bleibt im `store`. `None` = entfernen.
pub fn write_checked(file: &Path, seen: Option<&str>, new: Option<&[u8]>, store: &Store) -> Result<bool, String> {
    let now = match fs::read(file) {
        Ok(b) => Some(b),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(failed(file, &e)),
    };
    if now.as_ref().map(|b| hash(&clean(b.clone()))).as_deref() != seen {
        return Ok(false);
    }
    let io = |e: io::Error| format!("REMOTE_SYNC_UNWRITABLE: {} ({:?})", file.file_name().unwrap_or_default().to_string_lossy(), e.kind());
    if let Some(old) = &now {
        store.keep(file, old).map_err(io)?;
    }
    match new {
        Some(b) => file.parent().map_or(Ok(()), fs::create_dir_all).and_then(|()| atomic_write(file, b)).map_err(io)?,
        None => fs::remove_file(file).map_err(io)?,
    }
    Ok(true)
}
