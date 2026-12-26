//! Die Titel des Decks für die Statuszeilen auf dem Server: der Cache dazu liegt nur hier.
//! Geschickt wird beim Verbinden und danach mit jedem Lebenszeichen, wenn sich etwas geändert hat.

use deck_core::claude::summary_cache::{deck_title, summary_dir};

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
}
