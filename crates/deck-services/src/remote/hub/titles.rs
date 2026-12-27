//! Titel und Kacheln des Decks für die Statuszeilen auf dem Server: beides kennt nur das Deck.
//! Geschickt wird beim Verbinden und danach mit jedem Lebenszeichen, wenn sich etwas geändert hat.

use deck_core::claude::summary_cache::{deck_title, summary_dir};

use deck_core::paths::load_json;
use deck_core::tile_refs::{TileRefs, refs_path};

use super::*;

impl Shared {
    pub(super) fn send_titles(&self, i: &mut Inner) {
        let cache = summary_dir(&self.paths.state_dir);
        let titles: BTreeMap<String, SessionTitle> = i
            .slots
            .sessions
            .iter()
            .filter_map(|(name, e)| Some((name.clone(), SessionTitle { title: deck_title(&cache, &e.session_id)?, session_id: e.session_id.clone() })))
            .collect();
        if i.titles != titles {
            i.send(ToServer::Titles { titles: titles.clone() });
            i.titles = titles;
        }
    }

    pub(super) fn send_tiles(&self, i: &mut Inner) {
        let tile = |slot: &str| {
            let refs = load_json(&refs_path(&self.paths.state_dir, slot)).map(|v| TileRefs::parse(&v)).unwrap_or_default();
            TileRefs { slot: Some(slot.to_string()), ..refs }.to_json()
        };
        let tiles: BTreeMap<String, Value> = i.slots.sessions.iter().filter_map(|(name, e)| Some((name.clone(), tile(e.slot.as_deref()?)))).collect();
        if i.tiles != tiles {
            i.send(ToServer::Tiles { tiles: tiles.clone() });
            i.tiles = tiles;
        }
    }
}
