//! Die Ablage der Brücke auf einer Seite: was hinaus soll, was die andere Seite dazu sagte,
//! und welche Chats dort laufen. `deck-chat` und die Verbindung reden nur über sie.
//!
//! | Datei | Inhalt |
//! |---|---|
//! | `out/<id>.json` | Nachricht, die noch niemand bestätigt hat |
//! | `out/<id>.late` | der Absender wartet nicht mehr auf das Ergebnis |
//! | `ask/<id>.json` | Auftrag an die andere Seite, geht höchstens einmal hinaus |
//! | `done/<id>.json` | Ergebnis für den wartenden Absender |
//! | `there.json` | Chats der anderen Seite |
//! | `got.json` | zuletzt Zugestelltes, gegen doppelte Zustellung nach einem Abbruch |
//! | `up` | Lebenszeichen der Verbindung |

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use super::{Chat, Place};
use super::letter::Letter;
use super::task::{Report, Task};
use crate::paths::{load_json, save_json};

/// So alt darf das Lebenszeichen sein.
const QUIET: Duration = Duration::from_secs(90);
/// Ein Ergebnis, das niemand abholte.
const FORGOTTEN: Duration = Duration::from_secs(3600);
/// Ein Auftrag, dessen Absender nicht mehr wartet.
const STALE_S: f64 = 60.0;
/// So viele Zustellungen bleiben gemerkt.
const REMEMBERED: usize = 200;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Outcome {
    pub id: String,
    /// Leer = zugestellt.
    pub problem: String,
}

#[derive(Debug, Clone)]
pub struct Post {
    dir: PathBuf,
}

fn load<T: DeserializeOwned>(p: &Path) -> Option<T> {
    load_json(p).and_then(|v| serde_json::from_value(v).ok())
}

fn save<T: Serialize>(p: &Path, v: &T) -> io::Result<()> {
    save_json(p, &serde_json::to_value(v)?)
}

fn age(p: &Path) -> Option<Duration> {
    SystemTime::now().duration_since(fs::metadata(p).ok()?.modified().ok()?).ok()
}

/// Die Kennung kommt von der anderen Seite und wird ein Dateiname.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 80 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// Eindeutig über beide Seiten und alle Aufrufe.
pub fn fresh_id(place: Place) -> String {
    static N: AtomicU32 = AtomicU32::new(0);
    let t = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    format!("{}-{}-{t:x}-{}", place.name(), std::process::id(), N.fetch_add(1, Ordering::Relaxed))
}

impl Post {
    pub fn new(dir: PathBuf) -> Post {
        Post { dir }
    }

    fn out(&self, id: &str, kind: &str) -> PathBuf {
        self.dir.join("out").join(format!("{id}.{kind}"))
    }

    fn result(&self, id: &str) -> PathBuf {
        self.dir.join("done").join(format!("{id}.json"))
    }

    pub fn put(&self, l: &Letter) -> io::Result<()> {
        save(&self.out(&l.id, "json"), l)
    }

    /// Unbestätigte Nachrichten, die älteste zuerst.
    pub fn waiting(&self) -> Vec<Letter> {
        let files = fs::read_dir(self.dir.join("out")).into_iter().flatten().flatten().map(|e| e.path());
        let mut all: Vec<Letter> = files.filter(|p| p.extension().is_some_and(|x| x == "json")).filter_map(|p| load(&p)).filter(|l: &Letter| valid_id(&l.id)).collect();
        all.sort_by(|a, b| a.at.total_cmp(&b.at));
        all
    }

    /// Das Ergebnis, sobald es da ist (und nur einmal).
    pub fn outcome(&self, id: &str) -> Option<Outcome> {
        let p = self.result(id);
        let o = load(&p)?;
        let _ = fs::remove_file(p);
        Some(o)
    }

    /// Der Absender geht, bevor es ein Ergebnis gibt.
    pub fn leave(&self, id: &str) -> io::Result<()> {
        fs::write(self.out(id, "late"), "")
    }

    /// Die andere Seite hat geantwortet. Gibt die Nachricht zurück, wenn niemand mehr auf das
    /// Ergebnis wartet.
    pub fn settle(&self, o: &Outcome) -> io::Result<Option<Letter>> {
        if !valid_id(&o.id) {
            return Ok(None);
        }
        let (file, late) = (self.out(&o.id, "json"), self.out(&o.id, "late"));
        let Some(l) = load::<Letter>(&file) else { return Ok(None) };
        let alone = late.exists();
        if !alone {
            save(&self.result(&o.id), o)?;
        }
        fs::remove_file(file)?;
        let _ = fs::remove_file(late);
        Ok(alone.then_some(l))
    }

    /// Was bei der Zustellung dieser Nachricht herauskam, falls sie schon einmal hier war.
    pub fn delivered(&self, id: &str) -> Option<Outcome> {
        load::<Vec<Outcome>>(&self.dir.join("got.json"))?.into_iter().find(|o| o.id == id)
    }

    pub fn remember(&self, o: &Outcome) -> io::Result<()> {
        let p = self.dir.join("got.json");
        let mut all: Vec<Outcome> = load(&p).unwrap_or_default();
        all.push(o.clone());
        all.drain(..all.len().saturating_sub(REMEMBERED));
        save(&p, &all)
    }

    fn asked(&self, id: &str) -> PathBuf {
        self.dir.join("ask").join(format!("{id}.json"))
    }

    pub fn ask(&self, t: &Task) -> io::Result<()> {
        save(&self.asked(&t.id), t)
    }

    /// Den Auftrag zurückziehen; `true` = er war noch hier, drüben weiß niemand davon.
    pub fn withdraw(&self, id: &str) -> bool {
        fs::remove_file(self.asked(id)).is_ok()
    }

    /// Neue Aufträge. Jeder nur einmal, auch nach einem Abbruch: zweimal gestartet wäre schlimmer
    /// als gar nicht.
    pub fn tasks(&self, now: f64) -> Vec<Task> {
        let files = fs::read_dir(self.dir.join("ask")).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json"));
        files.filter_map(|p| load::<Task>(&p).filter(|_| fs::remove_file(p).is_ok())).filter(|t| valid_id(&t.id) && now - t.at < STALE_S).collect()
    }

    pub fn answer(&self, r: &Report) -> io::Result<()> {
        if valid_id(&r.id) { save(&self.result(&r.id), r) } else { Ok(()) }
    }

    pub fn answered(&self, id: &str) -> Option<Report> {
        let p = self.result(id);
        let r = load(&p)?;
        let _ = fs::remove_file(p);
        Some(r)
    }

    pub fn there(&self) -> Vec<Chat> {
        load(&self.dir.join("there.json")).unwrap_or_default()
    }

    pub fn set_there(&self, all: &[Chat]) -> io::Result<()> {
        save(&self.dir.join("there.json"), &all)
    }

    /// Lebenszeichen; räumt dabei nicht abgeholte Ergebnisse weg.
    pub fn touch(&self) -> io::Result<()> {
        fs::create_dir_all(&self.dir)?;
        for e in fs::read_dir(self.dir.join("done")).into_iter().flatten().flatten() {
            if age(&e.path()).is_some_and(|a| a > FORGOTTEN) {
                let _ = fs::remove_file(e.path());
            }
        }
        // Mit Inhalt: Windows lässt die Zeit einer leeren Datei stehen, wenn man nichts hineinschreibt.
        fs::write(self.dir.join("up"), "1")
    }

    pub fn down(&self) {
        let _ = fs::remove_file(self.dir.join("up"));
    }

    pub fn is_up(&self) -> bool {
        age(&self.dir.join("up")).is_some_and(|a| a < QUIET)
    }

    /// Gab es je eine andere Seite?
    pub fn is_known(&self) -> bool {
        self.dir.join("there.json").exists()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_sign_of_life_counts_anew() {
        let d = tempfile::tempdir().unwrap();
        let post = Post::new(d.path().join("chats"));
        post.touch().unwrap();
        let old = std::time::SystemTime::now() - 2 * QUIET;
        fs::File::options().write(true).open(d.path().join("chats/up")).unwrap().set_modified(old).unwrap();
        assert!(!post.is_up());
        post.touch().unwrap();
        assert!(post.is_up());
    }
}
