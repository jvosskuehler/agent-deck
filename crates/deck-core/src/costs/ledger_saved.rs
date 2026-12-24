//! Das Gedächtnis der Kostenrechnung auf der Platte: ohne liest jeder Start des Decks alle
//! Transcripts der letzten Wochen neu (gemessen 5,8 GB in über einer Minute).
//!
//! Gültig nur für dieselben Preise, Ticket-Regeln und dasselbe Projektkürzel: gebuchte Antworten tragen
//! Kosten und Ticket schon. Sonst wird die Datei übergangen und alles neu gelesen. Von den
//! Transcripts steht nichts darin außer Ticketnummern, Zeiten, Kosten und Dateinamen.

use serde::{Deserialize, Serialize};

use super::super::price::{HAIKU_LONG, PRICES, UNIT_USD_PER_MTOK};
use super::*;

const VERSION: u32 = 1;

/// (Zeit, Ticket oder -1, Modell, Input, Output, Cache schreiben, Cache lesen, Kennung)
type SavedReply = (f64, i64, u16, f64, f64, f64, f64, u64);

#[derive(Serialize, Deserialize)]
struct SavedTrack {
    key: String,
    parent: Option<String>,
    current: Option<u32>,
    tickets: BTreeSet<u32>,
    timeline: Vec<(f64, u32)>,
    replies: Vec<SavedReply>,
}

#[derive(Serialize, Deserialize)]
struct Saved {
    version: u32,
    /// Preise, Ticket-Regeln und Projektkürzel, mit denen gebucht wurde.
    basis: String,
    born: f64,
    /// Je Datei: bis zu welchem Byte gelesen.
    offsets: Vec<(String, u64)>,
    tickets: Vec<String>,
    models: Vec<String>,
    unpriced: HashMap<String, u64>,
    tracks: Vec<SavedTrack>,
}

fn basis(prefix: &str, rules: &TicketRules) -> String {
    format!("{prefix}|{}|{PRICES:?}|{HAIKU_LONG:?}|{UNIT_USD_PER_MTOK}", rules.name)
}

/// Auf ein Hundertstel Token: mehr sieht niemand, und die Datei wird ein Drittel kleiner.
fn short(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

impl CostLedger {
    /// Alles samt den Lesestellen der Dateien, für [`CostLedger::load`].
    pub fn save(&self, prefix: &str, offsets: Vec<(String, u64)>) -> Vec<u8> {
        let reply = |r: &Booked| (r.at, r.current.map_or(-1, i64::from), r.model, short(r.mix.input), short(r.mix.output), short(r.mix.write), short(r.mix.read), r.id);
        let track = |(key, t): (&String, &Track)| SavedTrack {
            key: key.clone(),
            parent: t.parent.clone(),
            current: t.current,
            tickets: t.tickets.clone(),
            timeline: t.timeline.clone(),
            replies: t.replies.iter().map(reply).collect(),
        };
        let saved = Saved {
            version: VERSION,
            basis: basis(prefix, &self.rules),
            born: self.born,
            offsets,
            tickets: self.tickets.clone(),
            models: self.models.clone(),
            unpriced: self.unpriced.clone(),
            tracks: self.tracks.iter().map(track).collect(),
        };
        serde_json::to_vec(&saved).unwrap_or_default()
    }

    /// Gegenstück zu [`CostLedger::save`]: Gedächtnis und Lesestellen. `None`, wenn die Datei
    /// kaputt ist oder mit anderen Preisen oder anderem Kürzel gebucht wurde.
    pub fn load(bytes: &[u8], prefix: &str, rules: TicketRules) -> Option<(CostLedger, Vec<(String, u64)>)> {
        let saved: Saved = serde_json::from_slice(bytes).ok()?;
        if saved.version != VERSION || saved.basis != basis(prefix, &rules) {
            return None;
        }
        let (tickets, models) = (saved.tickets.len() as u32, saved.models.len() as u16);
        let mut out = CostLedger {
            ticket_ix: saved.tickets.iter().enumerate().map(|(i, t)| (t.clone(), i as u32)).collect(),
            tickets: saved.tickets,
            models: saved.models,
            unpriced: saved.unpriced,
            born: saved.born,
            rules,
            ..CostLedger::default()
        };
        for t in saved.tracks {
            let known = t.current.iter().chain(&t.tickets).chain(t.timeline.iter().map(|(_, i)| i)).all(|i| *i < tickets);
            if !known || t.replies.iter().any(|r| r.1 >= i64::from(tickets) || r.2 >= models) {
                return None;
            }
            out.seen.extend(t.replies.iter().map(|r| r.7));
            let replies = t.replies.into_iter().map(|(at, ticket, model, input, output, write, read, id)| Booked {
                at,
                current: u32::try_from(ticket).ok(),
                model,
                mix: CostMix { input, output, write, read },
                id,
            });
            let track = Track { parent: t.parent, current: t.current, tickets: t.tickets, timeline: t.timeline, replies: replies.collect() };
            out.tracks.insert(t.key, track);
        }
        Some((out, saved.offsets))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load(bytes: &[u8], prefix: &str) -> Option<(CostLedger, Vec<(String, u64)>)> {
        CostLedger::load(bytes, prefix, TicketRules::default())
    }

    fn line(id: &str, at: &str) -> String {
        format!(
            r#"{{"type":"assistant","timestamp":"{at}","cwd":"C:\\R\\wt\\4258-api","message":{{"id":"{id}","model":"claude-opus-5-6","usage":{{"input_tokens":1000,"output_tokens":50}}}}}}"#
        )
    }

    #[test]
    fn a_reloaded_ledger_shows_the_same_and_still_counts_each_reply_once() {
        let now = 1_794_826_800.0;
        let mut l = CostLedger::default();
        l.add_line("s1", None, &line("a", "2026-11-16T09:00:00Z"), "DEMO");
        l.add_line("s1/agent-1", Some("s1"), &line("b", "2026-11-16T09:01:00Z"), "DEMO");
        let bytes = l.save("DEMO", vec![("s1.jsonl".into(), 7)]);
        let (mut back, offsets) = load(&bytes, "DEMO").unwrap();
        assert_eq!(offsets, [("s1.jsonl".to_string(), 7)]);
        assert_eq!(back.view(now, 0), l.view(now, 0));
        assert!(!back.add_line("s1", None, &line("a", "2026-11-16T09:00:00Z"), "DEMO"), "schon gebucht");
        assert!(back.add_line("s1", None, &line("c", "2026-11-16T09:02:00Z"), "DEMO"));
    }

    #[test]
    fn another_prefix_other_rules_other_prices_or_a_broken_file_start_over() {
        let bytes = CostLedger::default().save("DEMO", Vec::new());
        assert!(load(&bytes, "DEMO").is_some());
        assert!(load(&bytes, "ANDERS").is_none());
        assert!(CostLedger::load(&bytes, "DEMO", TicketRules { name: "andere", ..TicketRules::default() }).is_none());
        let old = String::from_utf8(bytes.clone()).unwrap().replace("claude-opus-5-6", "claude-opus-4");
        assert!(load(old.as_bytes(), "DEMO").is_none());
        assert!(load(&bytes[..bytes.len() / 2], "DEMO").is_none());
    }
}
