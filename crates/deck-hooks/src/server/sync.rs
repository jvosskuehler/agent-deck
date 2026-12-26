//! Der Abgleich auf dem Server (`deck_core::remote::sync`): `sync-look` nennt den Stand,
//! `sync-put` nimmt entgegen, was der Laptop schickt, `sync-plugins` richtet Plugins ein.
//! Was hier jemand anders geschrieben hat, wird vor dem Ersetzen unter `sync/saved` aufgehoben.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use deck_core::paths::{atomic_write, load_json, save_json};
use deck_core::remote::is_plain_path;
use deck_core::remote::sync::settings::merged;
use deck_core::remote::sync::{ANSWER, Done, Look, PUT, Plugins, Put, PutFile, Seen, clean, hash, is_memory};
use serde_json::{Map, Value};

use super::Dirs;
use crate::env::unix_now;

const SETTINGS: &str = "settings.json";

pub fn root(dirs: &Dirs) -> PathBuf {
    dirs.base().join("sync")
}

/// Seit wann abgeglichen wird: ältere Arbeit auf dem Server geht den Laptop nichts an.
pub fn since(dirs: &Dirs) -> f64 {
    let file = root(dirs).join("since");
    fs::read_to_string(&file).ok().and_then(|t| t.trim().parse().ok()).unwrap_or_else(|| {
        let now = unix_now();
        let _ = fs::create_dir_all(root(dirs)).and_then(|()| fs::write(&file, format!("{now:.0}")));
        now
    })
}

fn answer<T: serde::Serialize>(v: &T) -> i32 {
    println!("{ANSWER}{}", serde_json::to_string(v).unwrap_or_default());
    0
}

fn failed(e: impl std::fmt::Display) -> i32 {
    eprintln!("Agent Deck: {e}");
    1
}

/// `None` = gibt es nicht. Ein Lesefehler ist keiner von beiden Fällen: dann bricht alles ab,
/// sonst gälte die Datei als gelöscht.
fn read(p: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(p) {
        Ok(b) => Ok(Some(clean(b))),
        Err(e) if matches!(e.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory) => Ok(None),
        Err(e) => Err(e),
    }
}

fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) -> io::Result<()> {
    for e in fs::read_dir(dir)? {
        let e = e?;
        let (kind, name) = (e.file_type()?, e.file_name());
        let Some(name) = name.to_str() else { continue };
        if kind.is_dir() && depth < 4 && !name.starts_with('.') {
            walk(&e.path(), depth + 1, out)?;
        } else if kind.is_file() && is_memory(name, e.metadata()?.len()) {
            out.push(e.path());
        }
    }
    Ok(())
}

/// Alle Erinnerungen, je Projekt ein Ordner `memory`.
fn memories(dirs: &Dirs) -> io::Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    let all = match fs::read_dir(dirs.home.join(".claude").join("projects")) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(out),
        r => r?,
    };
    for e in all {
        let e = e?;
        let dir = e.path().join("memory");
        if e.file_type()?.is_dir() && fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir()) {
            walk(&dir, 0, &mut out)?;
        }
    }
    Ok(out)
}

/// Ändert sich mit jeder Erinnerung, die hier jemand schreibt.
pub fn memory_stamp(dirs: &Dirs) -> String {
    let mut all: Vec<String> = memories(dirs)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|p| {
            let m = fs::metadata(&p).ok()?;
            Some(format!("{}\0{:?}\0{}", p.display(), m.modified().ok()?, m.len()))
        })
        .collect();
    all.sort();
    hash(all.join("\n").as_bytes())
}

pub fn look(dirs: &Dirs, input: impl Read) -> i32 {
    let Ok(ask) = serde_json::from_reader::<_, Look>(input) else { return 2 };
    let of = || -> io::Result<Seen> {
        let mut seen = Seen::default();
        for p in ask.paths.iter().filter(|p| is_plain_path(p)) {
            if let Some(b) = read(Path::new(p))? {
                seen.files.insert(p.clone(), hash(&b));
            }
        }
        for p in if ask.memories { memories(dirs)? } else { Vec::new() } {
            // Kein Text: der Laptop erfährt nichts davon und fasst es nicht an.
            if let (Some(b), Some(name)) = (read(&p)?.filter(|b| std::str::from_utf8(b).is_ok()), p.to_str()) {
                seen.files.insert(name.into(), hash(&b));
            }
        }
        for p in ask.read.iter().filter(|p| is_plain_path(p)) {
            if let Some(t) = read(Path::new(p))?.and_then(|b| String::from_utf8(b).ok()) {
                seen.texts.insert(p.clone(), t);
            }
        }
        Ok(seen)
    };
    of().map_or_else(|e| failed(format!("REMOTE_SYNC_UNREADABLE: {e}")), |s| answer(&s))
}

struct Taker<'a> {
    dirs: &'a Dirs,
    saved: PathBuf,
}

impl Taker<'_> {
    fn save(&self, path: &Path) -> io::Result<()> {
        let to = self.saved.join(path.strip_prefix("/").unwrap_or(path));
        to.parent().map_or(Ok(()), fs::create_dir_all)?;
        fs::copy(path, to).map(drop)
    }

    /// Leere Ordner nach dem Entfernen, nie `~/.claude` oder etwas darüber.
    fn tidy(&self, path: &Path) {
        let keep = self.dirs.home.join(".claude");
        for d in path.ancestors().skip(1).take_while(|d| d.starts_with(&keep) && *d != keep && d.parent() != Some(&keep)) {
            if fs::remove_dir(d).is_err() {
                return;
            }
        }
    }

    /// `false` = dort steht inzwischen etwas anderes.
    fn take(&self, f: &PutFile, from: &Path) -> io::Result<bool> {
        let path = Path::new(&f.path);
        if !is_plain_path(&f.path) {
            return Ok(false);
        }
        let now = read(path)?.map(|b| hash(&b));
        if now != f.expect {
            return Ok(false);
        }
        if f.save && now.is_some() {
            self.save(path)?;
        }
        if f.remove {
            if now.is_some() {
                fs::remove_file(path)?;
                self.tidy(path);
            }
            return Ok(true);
        }
        let bytes = fs::read(from)?;
        path.parent().map_or(Ok(()), fs::create_dir_all)?;
        atomic_write(path, &bytes)?;
        if bytes.starts_with(b"#!") {
            fs::set_permissions(path, fs::Permissions::from_mode(0o755))?;
        }
        Ok(true)
    }

    fn settings(&self, now: &Map<String, Value>) -> io::Result<()> {
        let (file, note) = (self.dirs.home.join(".claude").join(SETTINGS), root(self.dirs).join(SETTINGS));
        let object = |p: &Path| match load_json(p) {
            Some(Value::Object(m)) => Some(m),
            _ => None,
        };
        let there = fs::metadata(&file).is_ok_and(|m| m.len() > 0);
        let own = match object(&file) {
            Some(m) => m,
            // Unlesbar, aber da: nichts überschreiben, was jemand gerade von Hand ändert.
            None if there => return Err(io::Error::new(io::ErrorKind::InvalidData, "settings.json")),
            None => Map::new(),
        };
        let before = object(&note);
        let new = merged(&own, &before.clone().unwrap_or_default(), now);
        if new != own {
            if there && before.is_none() {
                self.save(&file)?;
            }
            fs::create_dir_all(self.dirs.home.join(".claude"))?;
            save_json(&file, &Value::Object(new))?;
        }
        if before.as_ref() != Some(now) {
            save_json(&note, &Value::Object(now.clone()))?;
        }
        Ok(())
    }
}

/// `tar` von stdin in einen eigenen Ordner, dann `f`; der Ordner geht danach weg.
pub fn unpacked<T>(dirs: &Dirs, f: impl FnOnce(&Path) -> Result<T, String>) -> Result<T, String> {
    let from = root(dirs).join(format!("incoming-{}", std::process::id()));
    let ok = fs::create_dir_all(&from).is_ok() && Command::new("tar").args(["xf", "-", "-C"]).arg(&from).stdin(Stdio::inherit()).status().is_ok_and(|s| s.success());
    let out = if ok { f(&from) } else { Err("REMOTE_SYNC_UNREADABLE".into()) };
    let _ = fs::remove_dir_all(&from);
    out
}

pub fn put(dirs: &Dirs) -> i32 {
    let done = unpacked(dirs, |from| {
        let put: Put = load_json(&from.join(PUT)).and_then(|v| serde_json::from_value(v).ok()).ok_or("REMOTE_SYNC_UNREADABLE")?;
        let lock = fs::File::create(root(dirs).join("lock")).map_err(|e| e.to_string())?;
        let _ = lock.lock();
        let t = Taker { dirs, saved: root(dirs).join("saved").join(format!("{:.0}", unix_now())) };
        let mut done = Done::default();
        for (i, f) in put.files.iter().enumerate() {
            if !t.take(f, &from.join(i.to_string())).map_err(|e| format!("REMOTE_SYNC_FAILED: {}: {e}", f.path))? {
                done.skipped.push(f.path.clone());
            }
        }
        if let Some(s) = &put.settings {
            t.settings(s).map_err(|e| format!("REMOTE_SYNC_SETTINGS_FAILED: {e}"))?;
        }
        Ok(done)
    });
    done.map_or_else(failed, |d| answer(&d))
}

fn claude(args: &[&str]) -> bool {
    let line = concat!(deck_core::find_claude!(), r#"exec claude "$@""#);
    let c = Command::new("bash").args(["-lic", line, "claude"]).args(args).current_dir("/").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
    c.is_ok_and(|s| s.success())
}

/// Fehlende Plugins einrichten; die Antwort nennt, was nicht ging.
pub fn plugins(dirs: &Dirs, input: impl Read) -> i32 {
    let Ok(p) = serde_json::from_reader::<_, Plugins>(input) else { return 2 };
    let dir = dirs.home.join(".claude").join("plugins");
    let names = |file: &str, key: Option<&str>| -> BTreeMap<String, Value> {
        let v = load_json(&dir.join(file)).unwrap_or_default();
        let v = key.map_or(Some(&v), |k| v.get(k)).cloned().unwrap_or_default();
        serde_json::from_value(v).unwrap_or_default()
    };
    let (markets, installed) = (names("known_marketplaces.json", None), names("installed_plugins.json", Some("plugins")));
    let mut bad = Vec::new();
    for id in p.wanted.iter().filter(|id| !id.starts_with('-') && !installed.contains_key(*id)) {
        let market = id.rsplit('@').next().unwrap_or_default();
        let source = p.markets.get(market).filter(|s| !s.starts_with('-') && !markets.contains_key(market));
        if let Some(s) = source {
            claude(&["plugin", "marketplace", "add", s]);
        }
        if !claude(&["plugin", "install", id, "--scope", "user"]) {
            bad.push(id.clone());
        }
    }
    answer(&bad)
}
