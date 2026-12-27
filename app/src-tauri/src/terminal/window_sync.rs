//! Blöcke und Slots pflegen (`deck/ui/windows.py`, Teile von `refresh.py`): Heimat-Block
//! anlegen, verwaiste Bindungen abräumen, neuen Chat fokussieren, „gesehen“ setzen.

use std::collections::BTreeSet;

use deck_core::config::WINDOWS;
use deck_core::deck_settings::usable_repos_root;

use crate::deck::Deck;

impl Deck {
    /// Den Heimat-Block sicherstellen: ein Windows-Terminal-Block über dem Ordner aller
    /// Repos (`repos_root`), beim Start schon da, noch ohne Agenten. Gibt es ihn
    /// (wt_hosts.json), behält er seinen Buchstaben; sonst bekommt er den ersten freien.
    /// Läuft beim Start und nach einer Änderung des Repos-Ordners. Taugt der Ordner nicht
    /// (nicht eingestellt, fehlt, kein git-Repo darin), gibt es keinen Heimat-Block; das
    /// Einstellungsfenster zeigt dann den Befund (`lib.rs`).
    pub fn ensure_home_terminal(&mut self) {
        self.home_win = None;
        self.repos_root = usable_repos_root(&self.store.settings);
        self.refresh_sync();
        self.refresh_guests();
        let Some(path) = self.repos_root.clone() else { return };
        let folder = path.to_string_lossy().into_owned();
        let key = norm(&folder);
        let existing = self.wt.blocks().into_iter().find(|(_, f)| norm(f) == key).map(|(w, _)| w);
        let win = match existing {
            Some(w) => w,
            None => {
                let free = WINDOWS.iter().find(|w| !self.store.bindings.contains_key(**w) && !self.wt.has(w));
                let Some(free) = free else { return };
                self.wt.open_repo(free, &folder);
                free.to_string()
            }
        };
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if self.store.bindings.get(&win) != Some(&name) {
            self.store.bindings.insert(win.clone(), name);
            self.store.save_bindings();
        }
        self.home_win = Some(win);
    }

    /// Eine Bindung ohne Windows-Terminal-Block abräumen (etwa die eines früheren
    /// VS-Code-Fensters), samt der Spuren ihrer Agenten: dieselbe Aufräumung wie beim
    /// Schließen, sonst blieben worktree und Marker verwaist.
    pub fn prune_stale_bindings(&mut self) {
        let stale: Vec<String> = self.store.bindings.keys().filter(|w| !self.wt.has(w)).cloned().collect();
        if stale.is_empty() {
            return;
        }
        for w in &stale {
            for slot in self.slots_for_window(w) {
                self.cleanup_worktrees(&slot);
                if self.store.tickets.remove(&slot).is_some() {
                    self.store.save_tickets();
                }
                self.clear_found_ticket(&slot);
                self.forget_slot(&slot);
            }
            self.store.bindings.remove(w);
            if self.active_slot.as_ref().is_some_and(|a| Deck::letter(a) == *w) {
                self.active_slot = None;
            }
        }
        self.store.save_bindings();
    }

    /// Von neuen ＋-Chats, sobald ihr Slot da ist, den zuletzt angeklickten auswählen und
    /// fokussieren. Das Fokus-Holen nicht, solange ein Dialog
    /// des Decks den Fokus hat.
    pub fn autofocus_new(&mut self, now: f64) {
        let Some(mut a) = self.await_new.take() else { return };
        let mut alive: Vec<String> = Vec::new();
        for win in a.slots.iter().map(|s| Deck::letter(s)).collect::<BTreeSet<_>>() {
            alive.extend(self.wt.terminals(&win));
        }
        let (up, focus) = deck_core::open_batch::arrivals(&a.slots, a.target.as_deref(), &alive);
        if !up.is_empty() {
            // Die Marke einer übernommenen Reserve abholen, sonst bliebe sie liegen.
            for s in &up {
                self.wt.take_from_reserve(s);
            }
            a.slots.retain(|s| !up.contains(s));
        }
        if let Some(slot) = a.target.take_if(|_| focus)
            && !self.modal
        {
            self.focus_slot(&slot);
        }
        if !a.slots.is_empty() && (self.modal || now - a.ts <= 8.0) {
            self.await_new = Some(a);
        }
    }

    /// In Windows Terminal vorgeholte Agentenfenster: „ungelesen“ → idle, wie ein Klick
    /// auf die Kachel. Die Kachel des zuletzt vorgeholten Agenten wird ausgewählt.
    pub fn mark_seen_read(&mut self, now: f64) {
        let seen = self.wt.drain_seen();
        if seen.is_empty() {
            return;
        }
        for slot in &seen {
            self.mark_read_at(slot, now);
        }
        if let Some(last) = seen.iter().rev().find(|s| self.shown_slots.contains(s)) {
            self.active_slot = Some(last.clone());
        }
    }

    /// Alle Slots dieses Fensters, an denen ein worktree hängen kann: aus Ticket,
    /// gemeldeter ID und worktree-Marker.
    pub fn slots_for_window(&self, win: &str) -> Vec<String> {
        let markers = deck_core::slot_state::read_found_worktrees(&self.paths.state_dir);
        let mut all: BTreeSet<String> = self.store.tickets.keys().cloned().collect();
        all.extend(self.found.keys().cloned());
        all.extend(markers.into_keys());
        all.into_iter().filter(|s| Deck::letter(s) == win).collect()
    }
}

/// Ordnerpfad zum Vergleichen: Trenner vereinheitlicht, ohne Schluss-Trenner, klein.
fn norm(p: &str) -> String {
    p.replace('/', "\\").trim_end_matches('\\').to_lowercase()
}
