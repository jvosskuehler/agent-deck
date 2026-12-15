//! Wann eine Reihe (ein Block über einem Ordner) wieder verschwindet: sobald sie
//! [`EMPTY_ROW_GRACE_S`] lang keinen Agenten mehr hat. Reihen entstehen über das Menü der
//! ＋-Karte für jeden Ordner neu; blieben sie leer stehen, wüchse das Deck mit jedem
//! Ordner, den man einmal benutzt hat. Zurück kommt ein Ordner über „Angeheftet“ und
//! „Letzte Sessions“. Die Heimat-Reihe bleibt immer.
//!
//! Die Frist deckt die Lücken, in denen eine Reihe kurz leer aussieht: das Fenster eines
//! eben gestarteten Agenten ist noch nicht da, ein abgestürzter wird gleich fortgesetzt
//! (der Aufrufer zählt ihn als belegt, solange `crash_resume` ihn hält).

use std::collections::HashMap;

/// So lange darf eine Reihe leer sein (s).
pub const EMPTY_ROW_GRACE_S: f64 = 30.0;

/// Merkt sich je Reihe, wann sie zuletzt belegt war.
#[derive(Debug, Clone, Default)]
pub struct RowKeeper {
    busy: HashMap<String, f64>,
}

impl RowKeeper {
    /// Eine Reihe wurde eben angelegt: sie zählt ab jetzt als belegt.
    pub fn opened(&mut self, win: &str, now: f64) {
        self.busy.insert(win.to_string(), now);
    }

    /// Die Reihen, die jetzt wegfallen. `rows` = jede Reihe mit „hat gerade einen Agenten
    /// (oder hält einen für das Fortsetzen)“. Eine Reihe, die zum ersten Mal leer gesehen
    /// wird (etwa nach einem Neustart des Decks), bekommt die volle Frist.
    pub fn empty_rows(&mut self, rows: &[(String, bool)], home: Option<&str>, now: f64) -> Vec<String> {
        self.busy.retain(|w, _| rows.iter().any(|(r, _)| r == w));
        let mut drop = Vec::new();
        for (w, busy) in rows {
            if home == Some(w.as_str()) {
                continue;
            }
            let since = self.busy.entry(w.clone()).or_insert(now);
            if *busy {
                *since = now;
            } else if now - *since >= EMPTY_ROW_GRACE_S {
                drop.push(w.clone());
            }
        }
        for w in &drop {
            self.busy.remove(w);
        }
        drop
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(r: &[(&str, bool)]) -> Vec<(String, bool)> {
        r.iter().map(|(w, b)| (w.to_string(), *b)).collect()
    }

    #[test]
    fn a_row_goes_once_it_was_empty_for_the_whole_grace() {
        let mut k = RowKeeper::default();
        assert!(k.empty_rows(&rows(&[("B", true)]), None, 100.0).is_empty());
        assert!(k.empty_rows(&rows(&[("B", false)]), None, 110.0).is_empty());
        assert!(k.empty_rows(&rows(&[("B", false)]), None, 129.9).is_empty());
        assert_eq!(k.empty_rows(&rows(&[("B", false)]), None, 130.0), ["B"]);
    }

    #[test]
    fn an_agent_coming_back_in_time_keeps_the_row() {
        let mut k = RowKeeper::default();
        k.empty_rows(&rows(&[("B", false)]), None, 0.0);
        k.empty_rows(&rows(&[("B", true)]), None, 25.0);
        assert!(k.empty_rows(&rows(&[("B", false)]), None, 50.0).is_empty());
        assert_eq!(k.empty_rows(&rows(&[("B", false)]), None, 55.0), ["B"]);
    }

    #[test]
    fn a_fresh_row_waits_for_its_first_agent() {
        let mut k = RowKeeper::default();
        k.opened("C", 10.0);
        assert!(k.empty_rows(&rows(&[("C", false)]), None, 39.0).is_empty());
        assert_eq!(k.empty_rows(&rows(&[("C", false)]), None, 40.0), ["C"]);
    }

    #[test]
    fn the_home_row_never_goes() {
        let mut k = RowKeeper::default();
        k.empty_rows(&rows(&[("A", false)]), Some("A"), 0.0);
        assert!(k.empty_rows(&rows(&[("A", false)]), Some("A"), 1000.0).is_empty());
    }

    #[test]
    fn a_row_gone_by_other_means_is_forgotten_and_starts_over_when_it_returns() {
        let mut k = RowKeeper::default();
        k.empty_rows(&rows(&[("B", false)]), None, 0.0);
        k.empty_rows(&[], None, 20.0);
        assert!(k.empty_rows(&rows(&[("B", false)]), None, 40.0).is_empty(), "neue Frist ab 40");
    }
}
