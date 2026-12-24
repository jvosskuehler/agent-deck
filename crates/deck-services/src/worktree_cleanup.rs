//! Ticket-worktrees des Decks abräumen, sobald ihr Branch im Standardbranch steckt.
//! Die Regeln stehen in `deck_core::worktree_cleanup`; hier die git-Aufrufe, die
//! Merkliste (`worktrees.json`) und die Pausen.
//!
//! git läuft hinter [`GitCli`]: Tests geben eine Attrappe, kein Test startet git. Gelöscht
//! wird nur mit `git worktree remove` ohne `--force`; git selbst verweigert das bei
//! geänderten oder neuen Dateien, eine zweite Sperre neben der eigenen Prüfung.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use deck_core::paths::atomic_write;
use deck_core::worktree_cleanup::{
    DeckWorktree, FORGET_AFTER_S, Keep, Place, default_branch, in_use, merged_tree, repo_root,
};

use crate::remote::hub::is_busy;

#[path = "worktree_git.rs"]
mod git;
pub use git::{GitCli, RealGit};

/// Was ein Durchgang mit einem worktree gemacht hat; nur Wechsel kommen zurück.
#[derive(Debug, Clone, PartialEq)]
pub enum Swept {
    Removed { path: String },
    /// Bleibt stehen; nur gemeldet, wenn sich der Grund geändert hat.
    Kept { path: String, why: Keep },
    /// Nicht mehr verfolgt (Ordner weg, zu alt).
    Forgotten { path: String, why: &'static str },
    /// git verweigerte das Entfernen (Exit-Code).
    Failed { path: String, code: i32 },
}

#[derive(Default)]
struct Inner {
    list: Vec<DeckWorktree>,
    live: Vec<String>,
}

pub struct WorktreeCleanup {
    file: PathBuf,
    git: Arc<dyn GitCli>,
    inner: Mutex<Inner>,
    wake: (Mutex<bool>, Condvar),
}

impl WorktreeCleanup {
    /// `app_dir`: dort liegt `worktrees.json`.
    pub fn new(git: Arc<dyn GitCli>, app_dir: &Path) -> WorktreeCleanup {
        let file = app_dir.join("worktrees.json");
        let list = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        WorktreeCleanup { file, git, inner: Mutex::new(Inner { list, live: Vec::new() }), wake: (Mutex::new(false), Condvar::new()) }
    }

    /// Ein Slot ist frei geworden und hatte diesen worktree.
    pub fn remember(&self, path: &str, place: &Place, now: f64) {
        let mut inner = self.lock();
        if inner.list.iter().any(|w| w.path.eq_ignore_ascii_case(path)) {
            return;
        }
        inner.list.push(DeckWorktree::new(path, place, now));
        self.save(&inner.list);
        drop(inner);
        let (flag, cv) = &self.wake;
        *flag.lock().unwrap_or_else(|e| e.into_inner()) = true;
        cv.notify_all();
    }

    /// Ordner der lebenden Agenten (Marker, Arbeitsordner); jeden Takt neu.
    pub fn set_live(&self, dirs: Vec<String>) {
        self.lock().live = dirs;
    }

    pub fn tracked(&self) -> Vec<DeckWorktree> {
        self.lock().list.clone()
    }

    /// Bis zu `timeout` warten oder bis ein worktree dazukommt.
    pub fn wait(&self, timeout: Duration) {
        let (flag, cv) = &self.wake;
        let guard = flag.lock().unwrap_or_else(|e| e.into_inner());
        let (mut woke, _) = cv.wait_timeout_while(guard, timeout, |w| !*w).unwrap_or_else(|e| e.into_inner());
        *woke = false;
    }

    /// Alle fälligen worktrees ansehen. git läuft außerhalb der Sperre.
    pub fn sweep(&self, now: f64) -> Vec<Swept> {
        let due: Vec<DeckWorktree> = self.lock().list.iter().filter(|w| w.next_look <= now).cloned().collect();
        let mut out = Vec::new();
        for w in due {
            let verdict = self.look(&w, now);
            let mut inner = self.lock();
            let Some(i) = inner.list.iter().position(|x| x.path == w.path) else { continue };
            match verdict {
                Look::Gone(why) => {
                    inner.list.remove(i);
                    out.push(Swept::Forgotten { path: w.path, why });
                }
                Look::Removed => {
                    inner.list.remove(i);
                    out.push(Swept::Removed { path: w.path });
                }
                Look::Refused(code) => {
                    inner.list[i].postpone(now, Keep::Unknown);
                    out.push(Swept::Failed { path: w.path, code });
                }
                Look::Keep(why) => {
                    let changed = inner.list[i].kept_because != why.as_str();
                    inner.list[i].postpone(now, why);
                    if changed {
                        out.push(Swept::Kept { path: w.path, why });
                    }
                }
            }
            self.save(&inner.list);
        }
        out
    }

    fn look(&self, w: &DeckWorktree, now: f64) -> Look {
        if now - w.released_at > FORGET_AFTER_S {
            return Look::Gone("seit 30 Tagen nicht gemergt");
        }
        // In WSL und auf dem Server sagt ein fehlender Ordner hier nichts.
        if w.place() == Place::Windows && !Path::new(&w.path).is_dir() {
            return Look::Gone("Ordner gibt es nicht mehr");
        }
        if in_use(&w.path, &self.lock().live) {
            return Look::Keep(Keep::InUse);
        }
        match self.check(w) {
            Ok(root) => {
                if in_use(&w.path, &self.lock().live) {
                    return Look::Keep(Keep::InUse);
                }
                match self.git(w, &root, &["worktree", "remove", w.git_dir()]) {
                    Some((0, _)) => Look::Removed,
                    Some((code, _)) if !w.server.is_empty() && is_busy(code) => Look::Keep(Keep::InUse),
                    Some((code, _)) => Look::Refused(code),
                    None => Look::Keep(Keep::Unknown),
                }
            }
            Err(why) => Look::Keep(why),
        }
    }

    /// Alle Bedingungen außer „in Gebrauch“; `Ok` = die Repo-Wurzel, von der aus entfernt wird.
    fn check(&self, w: &DeckWorktree) -> Result<String, Keep> {
        let dir = w.git_dir();
        let run = |args: &[&str]| self.git(w, dir, args).ok_or(Keep::Unknown);
        match run(&["status", "--porcelain"])? {
            (0, out) if out.trim().is_empty() => {}
            (0, _) => return Err(Keep::Uncommitted),
            _ => return Err(Keep::Unknown),
        }
        let branch = match run(&["symbolic-ref", "--quiet", "--short", "HEAD"])? {
            (0, b) if !b.trim().is_empty() => b.trim().to_string(),
            _ => return Err(Keep::Detached),
        };
        match run(&["config", "--get", &format!("branch.{branch}.remote")])? {
            (0, r) if !r.trim().is_empty() => {}
            _ => return Err(Keep::NeverPushed),
        }
        let root = match run(&["rev-parse", "--path-format=absolute", "--git-common-dir"])? {
            (0, d) => repo_root(&d).ok_or(Keep::Unknown)?,
            _ => return Err(Keep::Unknown),
        };
        if run(&["fetch", "--quiet", "--prune", "origin"])?.0 != 0 {
            return Err(Keep::Unknown);
        }
        let main = match run(&["symbolic-ref", "refs/remotes/origin/HEAD"])? {
            (0, r) => default_branch(&r),
            _ => None,
        }
        .or_else(|| {
            ["origin/main", "origin/master"].into_iter().find(|b| matches!(run(&["rev-parse", "--verify", "--quiet", b]), Ok((0, _)))).map(String::from)
        })
        .ok_or(Keep::Unknown)?;
        let main_tree = match run(&["rev-parse", &format!("{main}^{{tree}}")])? {
            (0, t) => t.trim().to_string(),
            _ => return Err(Keep::Unknown),
        };
        match run(&["merge-tree", "--write-tree", &main, "HEAD"])? {
            (0, out) if merged_tree(&out) == Some(main_tree.as_str()) => Ok(root),
            (0, out) if merged_tree(&out).is_some() => Err(Keep::NotMerged),
            (1, _) => Err(Keep::NotMerged),
            _ => Err(Keep::Unknown),
        }
    }

    fn git(&self, w: &DeckWorktree, dir: &str, args: &[&str]) -> Option<(i32, String)> {
        self.git.git(&w.place(), dir, args).ok()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn save(&self, list: &[DeckWorktree]) {
        if let Ok(bytes) = serde_json::to_vec_pretty(list) {
            let _ = atomic_write(&self.file, &bytes);
        }
    }
}

enum Look {
    Gone(&'static str),
    Removed,
    Refused(i32),
    Keep(Keep),
}

#[cfg(test)]
#[path = "worktree_cleanup_tests.rs"]
mod tests;
