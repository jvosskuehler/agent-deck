//! Ruhende Kacheln ergänzen (Regeln: `deck_core::quiet_tile`): wie viele Arbeiter und
//! Subagents für einen Chat laufen, und ob sein `claude` noch vor einer Startfrage steht.

use std::collections::HashMap;
use std::path::Path;

use deck_core::deck_view::StatusMemory;
use deck_core::field::text;
use deck_core::orphans::marker_value;
use deck_core::quiet_tile::{self, Behind, SILENT_START_S};
use deck_core::restore::Env;
use deck_core::view::{DeckView, Status};
use deck_services::worker::places::Places;
use deck_services::worker::real::alive;
use deck_services::worker::watch::WorkerWatch;

use crate::deck::Deck;

pub struct QuietTiles {
    pub(crate) workers: WorkerWatch,
    memory: StatusMemory,
}

impl QuietTiles {
    pub fn new(app_dir: &Path) -> QuietTiles {
        QuietTiles { workers: WorkerWatch::new(Places::under(app_dir), alive), memory: StatusMemory::default() }
    }
}

impl Deck {
    pub fn fill_quiet_tiles(&mut self, view: &mut DeckView, now: f64) {
        let started = self.wt.started();
        let idle: Vec<String> = view.blocks.iter().flat_map(|b| &b.tiles).filter(|t| t.status == Status::Idle).map(|t| t.slot.clone()).collect();
        let hub = self.remote.hub.as_ref();
        let (on_server, server_slots) = hub.map(|h| (h.workers(), h.slots())).unwrap_or_default();
        let local = self.quiet.workers.live(now);
        // Ein Chat kann auf beiden Seiten welche haben (`deck_core::chats::task`).
        let all = || on_server.iter().map(|w| (&w.owner, w.phase)).chain(local.iter().map(|w| (&w.owner, w.phase)));
        let mut behind = HashMap::new();
        for slot in idle {
            let st = self.states.get(&slot);
            let session = st.and_then(|s| text(s.get("session_id"))).unwrap_or_default().to_string();
            let subagents = quiet_tile::subagents(st, now);
            // Ein fortgesetzter Chat meldet keinen Start, aber seine Statuszeile schreibt.
            let silent = st.is_none() && !self.live.contains_key(&slot);
            let silent_start = silent && started.get(&slot).is_some_and(|at| now - at >= SILENT_START_S);
            let (running, queued) = if self.wt.env_of(&slot) == Env::Remote {
                // Auf dem Server ist der Name der Sitzung die Herkunftsmarke.
                quiet_tile::workers(all(), &session, server_slots.name_of(&slot).unwrap_or_default())
            } else {
                let shell = self.wt.shell_of(&slot).map(|(pid, created)| marker_value(pid, created)).unwrap_or_default();
                quiet_tile::workers(all(), &session, &shell)
            };
            behind.insert(slot, Behind { running, queued, subagents, silent_start });
        }
        quiet_tile::apply(view, &behind, &mut self.quiet.memory, now, self.lang);
    }
}
