//! Ein Ticket an einen Agenten geben (`deck/ui/ticket.py`); der Agent legt sich selbst
//! einen git worktree an und meldet dessen Pfad in `state\<slot>.worktree`. Wird der Slot
//! frei, vergisst das Deck den Marker und merkt sich den worktree, bis sein Branch
//! gemergt ist (`crate::worktree_cleanup`).

use std::fs;
use std::path::Path;

use deck_core::paths::{found_ticket_path, worktree_marker_path};
use deck_core::prompts::ticket_prompt;
use deck_core::restore::Env;
use deck_core::worktree_cleanup::Place;
use deck_core::wsl::AgentEnv;

use crate::deck::Deck;

impl Deck {
    /// Ordner des Blocks, wenn er in Windows Terminal über einem Ordner OHNE eigenes
    /// Git-Repo läuft (Heimat-Block): dort führte der normale Prompt ins Leere.
    fn hub_root(&self, slot: &str) -> Option<String> {
        let folder = self.wt.folder(&Deck::letter(slot))?;
        (!Path::new(&folder).join(".git").exists()).then_some(folder)
    }

    /// Ticket zuweisen („Zuweisen“ im Dialog): sofort auf der Karte, Prompt mit festem
    /// Branch. Ein vorheriger worktree dieses Slots wird erst abgeräumt, solange altes
    /// Ticket und Marker seinen Pfad noch verraten.
    pub fn assign_ticket(&mut self, slot: &str, ticket: &str) {
        let ticket = ticket.trim();
        if ticket.is_empty() || !self.wt.has(&Deck::letter(slot)) {
            return;
        }
        self.active_slot = Some(slot.to_string());
        self.cleanup_worktrees(slot);
        self.store.tickets.insert(slot.to_string(), ticket.to_string());
        self.store.save_tickets();
        self.clear_found_ticket(slot);
        self.clear_worktree_marker(slot);
        let prefix = self.ticket_prefix();
        // Pfade so, wie der Agent sie versteht: in WSL schreibt er den Marker über
        // `/mnt/c/…` und kennt die Repos unter ihrem Linux-Pfad.
        let env = self.env_of_slot(slot);
        let text = if let Some((state, own_slot, hub)) = self.remote_ticket_places(slot) {
            ticket_prompt(&state, &own_slot, ticket, "", &prefix, hub.as_deref())
        } else {
            let hub = self.hub_root(slot).map(|h| env.for_agent(&h));
            let state = std::path::PathBuf::from(env.for_agent(&self.paths.state_dir.to_string_lossy()));
            ticket_prompt(&state, slot, ticket, "", &prefix, hub.as_deref())
        };
        self.wt.send_text(slot, &text, true);
    }

    /// Zugewiesenes bzw. gemeldetes Ticket vergessen (nur Anzeige; Agent und worktree
    /// bleiben).
    pub fn clear_ticket(&mut self, slot: &str) {
        if self.store.tickets.remove(slot).is_some() {
            self.store.save_tickets();
        }
        self.clear_found_ticket(slot);
        self.found.remove(slot);
    }

    pub fn clear_found_ticket(&self, slot: &str) {
        let _ = fs::remove_file(found_ticket_path(&self.paths.state_dir, slot));
    }

    pub fn clear_worktree_marker(&self, slot: &str) {
        let _ = fs::remove_file(worktree_marker_path(&self.paths.state_dir, slot));
    }

    /// Der Slot wird frei (Agent zu, neues Ticket): Erweiterungen bekommen Slot und Ticket,
    /// solange Marker und Ticket noch da sind, dann vergisst das Deck den Marker.
    pub fn cleanup_worktrees(&mut self, slot: &str) {
        let ticket = self.store.tickets.get(slot).or_else(|| self.found.get(slot)).cloned();
        for e in self.ext.clone().iter() {
            e.on_slot_released(self, slot, ticket.as_deref());
        }
        if let Some(path) = self.worktrees.get(slot).filter(|p| !p.trim().is_empty())
            && let Some(place) = place_of(self.wt.env_of(slot), self.env_of_slot(slot), path)
        {
            self.services.remember_worktree(path, &place, crate::now());
        }
        self.clear_worktree_marker(slot);
    }
}

/// Wo git für diesen worktree läuft; `None`: der Agent lief auf einem Server, den es im
/// Deck nicht mehr gibt.
fn place_of(ran: Env, env: &AgentEnv, path: &str) -> Option<Place> {
    if ran == Env::Remote && env.remote().is_none() {
        return None;
    }
    if let Some(r) = env.remote() {
        return Some(Place::Server { host: r.host.to_string(), dir: r.to_linux(path)? });
    }
    let wsl = env.wsl().and_then(|w| Some(Place::Wsl { distro: w.distro.clone(), dir: w.to_linux(path)? }));
    Some(wsl.unwrap_or_default())
}
