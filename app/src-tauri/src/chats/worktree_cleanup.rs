//! Ticket-worktrees freier Slots abräumen, sobald ihr Branch gemergt ist: ein eigener
//! Thread, denn `git fetch` dauert (`deck_services::worktree_cleanup`).

use std::sync::Arc;
use std::time::Duration;

use deck_services::worktree_cleanup::{Swept, WorktreeCleanup};

use crate::applog::note;

/// So oft schaut der Thread nach fälligen worktrees; jeder hat seine eigene Pause.
const TICK: Duration = Duration::from_secs(30);

pub fn start(svc: Arc<WorktreeCleanup>) {
    let spawned = std::thread::Builder::new().name("worktree-cleanup".into()).spawn(move || {
        loop {
            for s in svc.sweep(crate::now()) {
                note(describe(&s));
            }
            svc.wait(TICK);
        }
    });
    if let Err(e) = spawned {
        note(format!("worktrees: Aufräum-Thread startet nicht: {e}"));
    }
}

fn describe(s: &Swept) -> String {
    match s {
        Swept::Removed { path } => format!("worktrees: {path} entfernt, Branch ist gemergt"),
        Swept::Kept { path, why } => format!("worktrees: {path} bleibt ({})", why.as_str()),
        Swept::Forgotten { path, why } => format!("worktrees: {path} nicht mehr verfolgt ({why})"),
        Swept::Failed { path, code } => format!("worktrees: git verweigert das Entfernen von {path} (Exit {code}), später noch einmal"),
    }
}
