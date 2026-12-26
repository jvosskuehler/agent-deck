//! Der letzte gemeinsame Stand mit einem Server (`<App-Ordner>\remote-sync\<Server>`): die
//! Prüfsummen aller Dateien und der Text der Erinnerungen, um zwei Änderungen
//! zusammenzuführen. In `replaced\<Tag>` liegt, was der Abgleich hier ersetzt oder entfernt hat.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use deck_core::paths::{atomic_write, load_json, save_json};
use deck_core::remote::sync::hash;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const KEEP_DAYS: i64 = 60;

#[derive(Default, Clone, PartialEq, Serialize, Deserialize)]
struct Index {
    files: BTreeMap<String, String>,
    #[serde(default)]
    settings: Option<Map<String, Value>>,
}

pub struct Store {
    dir: PathBuf,
    now: Index,
    saved: Index,
}

fn io_error(e: io::Error) -> String {
    format!("REMOTE_SYNC_UNSAVED: {:?}", e.kind())
}

impl Store {
    pub fn open(dir: PathBuf) -> Store {
        let now: Index = load_json(&dir.join("index.json")).and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
        Store { dir, saved: now.clone(), now }
    }

    pub fn base(&self) -> &BTreeMap<String, String> {
        &self.now.files
    }

    pub fn settings(&self) -> Option<Map<String, Value>> {
        self.now.settings.clone()
    }

    pub fn note_settings(&mut self, s: Option<Map<String, Value>>) -> Result<(), String> {
        self.now.settings = s;
        self.save()
    }

    fn text(&self, path: &str) -> PathBuf {
        self.dir.join("base").join(hash(path.as_bytes()))
    }

    /// Beide Seiten haben jetzt diesen Inhalt; `None` = beide haben sie nicht (mehr).
    pub fn agree(&mut self, path: &str, bytes: Option<&[u8]>) -> Result<(), String> {
        let file = self.text(path);
        match bytes {
            None => {
                self.now.files.remove(path);
                let _ = fs::remove_file(file);
            }
            Some(b) => {
                let h = hash(b);
                if self.now.files.get(path) != Some(&h) || !file.is_file() {
                    fs::create_dir_all(self.dir.join("base")).and_then(|()| atomic_write(&file, b)).map_err(io_error)?;
                    self.now.files.insert(path.into(), h);
                }
            }
        }
        Ok(())
    }

    pub fn save(&mut self) -> Result<(), String> {
        if self.now != self.saved {
            save_json(&self.dir.join("index.json"), &serde_json::to_value(&self.now).map_err(|e| e.to_string())?).map_err(io_error)?;
            self.saved = self.now.clone();
        }
        Ok(())
    }

    /// Eine Fassung aufheben, bevor sie hier verschwindet.
    pub fn keep(&self, file: &Path, bytes: &[u8]) -> io::Result<()> {
        let all = self.dir.join("replaced");
        let today = chrono::Local::now().date_naive();
        let dir = all.join(today.to_string());
        if !dir.exists() {
            fs::create_dir_all(&dir)?;
            for e in fs::read_dir(&all)?.flatten() {
                let day = e.file_name().to_str().and_then(|n| n.parse::<chrono::NaiveDate>().ok());
                if day.is_some_and(|d| (today - d).num_days() > KEEP_DAYS) {
                    let _ = fs::remove_dir_all(e.path());
                }
            }
        }
        // `<Projekt>\memory\<Datei>`: der Name allein kommt in mehreren Projekten vor.
        let parts: Vec<_> = file.components().rev().take(3).map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
        let name = parts.into_iter().rev().collect::<Vec<_>>().join("~").replace([':', '\\', '/'], "");
        let free = (0..).map(|n| dir.join(if n == 0 { name.clone() } else { format!("{name}.{n}") })).find(|p| !p.exists());
        free.map_or(Ok(()), |p| fs::write(p, bytes))
    }

    /// Zwei Änderungen am selben Text: Zeilen beider Seiten bleiben, wo sie sich widersprechen,
    /// stehen beide da (`git merge-file --union`).
    pub fn merge(&self, path: &str, here: &[u8], there: &[u8]) -> Result<Vec<u8>, String> {
        let dir = self.dir.join("merge");
        let write = |name: &str, b: &[u8]| -> io::Result<PathBuf> {
            fs::create_dir_all(&dir)?;
            let p = dir.join(name);
            fs::write(&p, b)?;
            Ok(p)
        };
        let base = fs::read(self.text(path)).unwrap_or_default();
        let files = write("here", here).and_then(|h| Ok((h, write("base", &base)?, write("there", there)?))).map_err(io_error)?;
        crate::guard::check("git aufrufen").map_err(|e| e.to_string())?;
        let out = Command::new("git").args(["merge-file", "-p", "--union"]).arg(&files.0).arg(&files.1).arg(&files.2).stdin(Stdio::null()).stderr(Stdio::null()).creation_flags(CREATE_NO_WINDOW).output();
        let _ = fs::remove_dir_all(&dir);
        match out {
            Ok(o) if o.status.success() => Ok(o.stdout),
            Ok(o) => Err(format!("REMOTE_SYNC_MERGE_FAILED: Exit {}", o.status.code().unwrap_or(-1))),
            Err(e) => Err(format!("REMOTE_SYNC_MERGE_FAILED: {:?}", e.kind())),
        }
    }
}
