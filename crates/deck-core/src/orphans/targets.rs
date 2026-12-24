//! Was das Deck an Prozessen eines geschlossenen Chats von selbst beendet, und in welcher
//! Reihenfolge.
//!
//! Ein Ziel ist ein Prozessbaum: `pnpm nx serve` startet node, das node, das den Port
//! hält. Beendet wird von oben nach unten, beginnend beim obersten noch lebenden, nicht
//! geschützten Prozess, nie ein geschützter dazwischen.

use std::collections::{HashMap, HashSet};

use super::model::{Key, Tracked};
use super::rules::{Protected, is_deck_exe, protected};
use super::tracker::Tracker;

/// So lange (s) bleiben die Prozesse eines geschlossenen Chats stehen. Ein Kontowechsel
/// und das Fortsetzen nach einem Absturz öffnen denselben Slot in dieser Zeit neu; dann
/// läuft der Chat weiter und behält seine Server.
pub const END_AFTER_S: f64 = 30.0;

fn protection(t: &Tracked) -> Option<Protected> {
    protected(t.pid, &t.exe, t.image.as_deref(), t.cmdline.as_deref(), t.session)
}

/// Darf dieser gemerkte Prozess beendet werden?
fn offerable(t: &Tracked) -> bool {
    protection(t).is_none()
}

/// Lebender gemerkter Elter (vor dem Kind gestartet, siehe tracker).
fn parent<'a>(alive: &HashMap<u32, &'a Tracked>, t: &Tracked) -> Option<&'a Tracked> {
    alive.get(&t.ppid).copied().filter(|p| p.start <= t.start && p.key() != t.key())
}

/// Beendbare Waisen ohne die Shells, unter denen noch ein Claude läuft: ein Chat im
/// Hintergrund (`/bg`) überlebt sein Fenster und braucht seine Befehle und Server. Je mit
/// ihrer Wurzel (oberster anbietbarer Vorfahr, sonst sie selbst) und der Tiefe darunter.
fn grouped(tr: &Tracker) -> Vec<(&Tracked, Key, usize)> {
    let orphans = tr.orphans();
    let alive: HashMap<u32, &Tracked> = orphans.iter().map(|t| (t.pid, *t)).collect();
    let in_use: HashSet<Key> = orphans.iter().filter(|t| protection(t) == Some(Protected::Claude)).map(|t| t.shell_key()).collect();
    let mut out = Vec::new();
    for t in orphans.iter().copied().filter(|t| offerable(t) && !in_use.contains(&t.shell_key())) {
        let (mut root, mut depth, mut steps) = (t.key(), 0usize, 0usize);
        let mut cur = t;
        let mut seen = HashSet::new();
        let mut foreign = false;
        while let Some(p) = parent(&alive, cur) {
            // Docker startet beendete Helfer (`wsl.exe`) sofort neu und kommt so nie hoch.
            if is_deck_exe(&p.exe) || protection(p) == Some(Protected::Docker) {
                foreign = true;
                break;
            }
            if !seen.insert(p.key()) || steps > 64 {
                break;
            }
            steps += 1;
            if offerable(p) {
                root = p.key();
                depth = steps;
            }
            cur = p;
        }
        // Was unter dem Deck oder Docker läuft, gehört keinem Chat: nie beenden.
        if !foreign {
            out.push((t, root, depth));
        }
    }
    out
}

/// Was das Beenden von `root` trifft, von oben nach unten. `None` = kein solches Ziel
/// (mehr): Prozess weg, Fenster wieder offen, geschützt oder nicht oben.
pub fn kill_order(tr: &Tracker, root: Key) -> Option<Vec<Key>> {
    let mut members: Vec<(usize, Key)> =
        grouped(tr).into_iter().filter(|(_, r, _)| *r == root).map(|(t, _, depth)| (depth, t.key())).collect();
    if !members.iter().any(|(_, k)| *k == root) {
        return None;
    }
    members.sort();
    Some(members.into_iter().map(|(_, k)| k).collect())
}

/// Die Wurzeln aller Ziele.
pub fn roots(tr: &Tracker) -> Vec<Key> {
    let mut r: Vec<Key> = grouped(tr).into_iter().filter(|(t, root, _)| t.key() == *root).map(|(t, ..)| t.key()).collect();
    r.sort();
    r
}

/// Die Wurzeln, die das Deck jetzt beendet: ihr Fenster ist seit [`END_AFTER_S`] zu, und
/// im selben Slot läuft kein neuer Agent.
pub fn abandoned(tr: &Tracker, now: f64) -> Vec<Key> {
    let live_slots: HashSet<&str> = tr.shells().iter().filter(|r| r.closed_at.is_none()).map(|r| r.slot.as_str()).collect();
    roots(tr)
        .into_iter()
        .filter(|root| {
            let Some(shell) = tr.get(*root).and_then(|t| tr.shell(t.shell_key())) else { return false };
            shell.closed_at.is_some_and(|c| now - c >= END_AFTER_S) && !live_slots.contains(shell.slot.as_str())
        })
        .collect()
}
