//! Arbeiter, die Chats auf dem Server hier starten (`deck-chat worker`, Regeln in
//! `deck_core::chats::task`).

use deck_core::chats::Place;
use deck_core::chats::task::guest_name;

use crate::deck::Deck;

impl Deck {
    /// Nach einem anderen Server oder Repos-Ordner: nur unter ihm dürfen sie arbeiten.
    pub(crate) fn refresh_guests(&self) {
        let Some(hub) = &self.remote.hub else { return };
        hub.set_guests(self.repos_root.clone().filter(|_| self.remote.env.is_some()));
    }

    /// Die Namen derer, die gerade arbeiten oder warten.
    pub(crate) fn guests(&self) -> Vec<String> {
        let mut running: Vec<String> = self.quiet.workers.last().iter().filter_map(|w| guest_name(Place::Server, &w.name).map(String::from)).collect();
        running.sort();
        running
    }
}
