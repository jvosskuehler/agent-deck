//! Gedächtnis der Kostenrechnung: alle Antworten der letzten Wochen mit Kosten und den
//! Ticket-Hinweisen ihrer Datei, daraus die Ansicht je Zeitraum ([`CostLedger::view`]).
//!
//! **Ticket je Antwort.** Das Ticket, in dessen worktree die Sitzung zuletzt gearbeitet
//! hat (`line.rs`). Vor dem ersten Treffer zählt eine Antwort nur, wenn die Sitzung genau
//! ein Ticket hat; ein Subagent ohne eigenen Treffer erbt das Ticket seiner Sitzung zu
//! diesem Zeitpunkt. Der Rest steht unter „ohne Ticket“ (Schlüssel `""`). Jede Antwort
//! zählt einmal (`message.id`), auch wenn sie in mehreren Dateien steht (weitere Konten,
//! fortgesetzte Sitzungen).

use std::collections::{BTreeSet, HashMap, HashSet};

use super::line::{TicketRules, read_line};
use super::price::CostMix;
use super::view::{CostModel, CostRange, CostSeries, CostView, RANGES, RangeSpec};

/// Eine Antwort im Gedächtnis des Ledgers.
#[derive(Debug, Clone)]
struct Booked {
    at: f64,
    /// Ticket der Sitzung zu diesem Zeitpunkt (zuletzt benutzter worktree).
    current: Option<u32>,
    model: u16,
    mix: CostMix,
    /// Kennung der Antwort ([`id_of`]).
    id: u64,
}

/// Was der Ledger je Transcript-Datei weiß.
#[derive(Debug, Clone, Default)]
struct Track {
    /// Sitzung, deren Ticket ein Subagent ohne eigenen Treffer erbt.
    parent: Option<String>,
    current: Option<u32>,
    tickets: BTreeSet<u32>,
    /// (Zeit, Ticket) je Wechsel, für Subagenten.
    timeline: Vec<(f64, u32)>,
    replies: Vec<Booked>,
}

impl Track {
    fn only(&self) -> Option<u32> {
        if self.tickets.len() == 1 { self.tickets.iter().next().copied() } else { None }
    }

    fn at(&self, t: f64) -> Option<u32> {
        let i = self.timeline.partition_point(|(at, _)| *at <= t);
        if i > 0 { Some(self.timeline[i - 1].1) } else { self.only() }
    }
}

type Attributed = (f64, Option<u32>, u16, CostMix);

/// Alle Antworten der letzten Wochen mit Kosten und Ticket-Hinweisen.
#[derive(Debug, Clone, Default)]
pub struct CostLedger {
    rules: TicketRules,
    tracks: HashMap<String, Track>,
    /// Seit wann dieses Gedächtnis wächst (Unix-Sekunden, 0 = noch nie gespeichert).
    pub born: f64,
    /// Kennungen aller gemerkten Antworten.
    seen: HashSet<u64>,
    tickets: Vec<String>,
    ticket_ix: HashMap<String, u32>,
    models: Vec<String>,
    /// Antworten ohne Preis je Modell (fürs Protokoll).
    pub unpriced: HashMap<String, u64>,
}

/// Kennung einer Antwort als Zahl (FNV-1a, 64 Bit): bei hunderttausend Antworten im
/// Gedächtnis ein Zehntel des Platzes. Fest, weil sie gespeichert wird.
fn id_of(id: &str) -> u64 {
    id.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3))
}

impl CostLedger {
    /// Leer, mit eigenen Regeln für die Tickets (sonst [`CostLedger::default`]).
    pub fn with_rules(rules: TicketRules) -> CostLedger {
        CostLedger { rules, ..CostLedger::default() }
    }

    fn ticket(&mut self, name: &str) -> u32 {
        if let Some(i) = self.ticket_ix.get(name) {
            return *i;
        }
        let i = self.tickets.len() as u32;
        self.tickets.push(name.to_string());
        self.ticket_ix.insert(name.to_string(), i);
        i
    }

    fn model(&mut self, name: &str) -> u16 {
        match self.models.iter().position(|m| m == name) {
            Some(i) => i as u16,
            None => {
                self.models.push(name.to_string());
                (self.models.len() - 1) as u16
            }
        }
    }

    /// Eine Zeile der Datei `key` verbuchen. `parent` = Sitzung eines Subagenten
    /// (Schlüssel ihrer Datei). Gibt zurück, ob eine neue Antwort dazukam.
    pub fn add_line(&mut self, key: &str, parent: Option<&str>, line: &str, prefix: &str) -> bool {
        let Some(f) = read_line(line, prefix, &self.rules) else { return false };
        let hits: Vec<u32> = f.hits.iter().map(|h| self.ticket(h)).collect();
        let model = f.reply.as_ref().map(|r| self.model(&r.model));
        let new_id = f.reply.as_ref().is_some_and(|r| self.seen.insert(id_of(&r.id)));
        let track = self.tracks.entry(key.to_string()).or_default();
        if track.parent.is_none() {
            track.parent = parent.map(String::from);
        }
        for h in hits {
            track.current = Some(h);
            track.tickets.insert(h);
        }
        if let Some(now) = track.current.filter(|_| !f.hits.is_empty())
            && track.timeline.last().is_none_or(|(_, before)| *before != now)
        {
            track.timeline.push((f.at, now));
        }
        if let Some(name) = f.unpriced {
            *self.unpriced.entry(name).or_default() += 1;
        }
        match (f.reply, model) {
            (Some(r), Some(m)) if new_id => {
                track.replies.push(Booked { at: f.at, current: track.current, model: m, mix: r.mix, id: id_of(&r.id) });
                true
            }
            _ => false,
        }
    }

    /// Antworten vor `before` vergessen (die Ansicht reicht 30 Tage zurück).
    pub fn prune(&mut self, before: f64) {
        for t in self.tracks.values_mut() {
            t.replies.retain(|r| {
                let keep = r.at >= before;
                if !keep {
                    self.seen.remove(&r.id);
                }
                keep
            });
        }
    }

    /// Zahl der gemerkten Antworten.
    pub fn len(&self) -> usize {
        self.tracks.values().map(|t| t.replies.len()).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Jede Antwort mit ihrem endgültigen Ticket: (Zeit, Ticket oder `None`, Modell, Kosten).
    fn attributed(&self) -> Vec<Attributed> {
        let mut out = Vec::with_capacity(self.len());
        for t in self.tracks.values() {
            let parent = t.parent.as_ref().and_then(|p| self.tracks.get(p));
            for r in &t.replies {
                let ticket = r.current.or_else(|| t.only()).or_else(|| parent.and_then(|p| p.at(r.at)));
                out.push((r.at, ticket, r.model, r.mix));
            }
        }
        out
    }

    /// Die Ansicht für `now` (Unix-Sekunden) bei Ortszeit `offset_s` (MEZ: 3600).
    pub fn view(&self, now: f64, offset_s: i64) -> CostView {
        let all = self.attributed();
        let month_start = now - 30.0 * 86_400.0;
        let mut month: HashMap<u32, f64> = HashMap::new();
        for (at, t, _, mix) in &all {
            if let (Some(t), true) = (t, *at >= month_start) {
                *month.entry(*t).or_default() += mix.total();
            }
        }
        let mut ranges: Vec<CostRange> = RANGES.iter().map(|r| self.range(r, &all, now, offset_s)).collect();
        // Farb-Tickets: je Zeitraum die bis zu sechs größten mit mindestens 3 %, vereinigt,
        // nach 30-Tage-Verbrauch, höchstens acht. Ein Ticket behält so seine Farbe.
        let mut pick: BTreeSet<String> = BTreeSet::new();
        for r in &ranges {
            let total: f64 = r.series.iter().map(|s| s.mix.total()).sum();
            let mut named: Vec<&CostSeries> = r.series.iter().filter(|s| !s.ticket.is_empty()).collect();
            named.sort_by(|a, b| b.mix.total().total_cmp(&a.mix.total()));
            pick.extend(named.iter().take(6).filter(|s| total > 0.0 && s.mix.total() / total >= 0.03).map(|s| s.ticket.clone()));
        }
        let vol = |name: &str| self.ticket_ix.get(name).and_then(|i| month.get(i)).copied().unwrap_or(0.0);
        let mut colored: Vec<String> = pick.into_iter().collect();
        colored.sort_by(|a, b| vol(b).total_cmp(&vol(a)).then(a.cmp(b)));
        colored.truncate(8);
        for r in &mut ranges {
            r.series.sort_by(|a, b| b.mix.total().total_cmp(&a.mix.total()).then(a.ticket.cmp(&b.ticket)));
        }
        let first_at = all.iter().map(|(at, ..)| *at).filter(|at| *at >= month_start).reduce(f64::min);
        CostView { ranges, colored, first_at, stand: now }
    }

    fn range(&self, spec: &RangeSpec, all: &[Attributed], now: f64, offset_s: i64) -> CostRange {
        let step = spec.step_s;
        let off = offset_s as f64;
        // Letzter Eimer: der, in dem `now` liegt, an Ortszeit ausgerichtet.
        let last = ((now + off) / step).floor() * step - off;
        let n = spec.buckets;
        let t0 = last - (n as f64 - 1.0) * step;
        let t1 = last + step;
        let mut series: HashMap<Option<u32>, (Vec<f64>, CostMix)> = HashMap::new();
        let mut models: HashMap<u16, f64> = HashMap::new();
        let mut prev = 0.0;
        for (at, t, m, mix) in all {
            if *at >= t0 - (t1 - t0) && *at < t0 {
                prev += mix.total();
            }
            if *at < t0 || *at >= t1 {
                continue;
            }
            let i = (((*at - t0) / step) as usize).min(n - 1);
            let e = series.entry(*t).or_insert_with(|| (vec![0.0; n], CostMix::default()));
            e.0[i] += mix.total();
            e.1.add(mix);
            *models.entry(*m).or_default() += mix.total();
        }
        let mut models: Vec<CostModel> =
            models.into_iter().map(|(m, v)| CostModel { model: self.models[m as usize].clone(), value: v.round() }).collect();
        models.sort_by(|a, b| b.value.total_cmp(&a.value).then(a.model.cmp(&b.model)));
        CostRange {
            key: spec.key.into(),
            starts: (0..n).map(|i| t0 + i as f64 * step).collect(),
            step_s: step,
            series: series
                .into_iter()
                .map(|(t, (values, mix))| CostSeries {
                    ticket: t.map(|i| self.tickets[i as usize].clone()).unwrap_or_default(),
                    values: values.into_iter().map(f64::round).collect(),
                    mix: mix.rounded(),
                })
                .collect(),
            prev: prev.round(),
            models,
        }
    }
}

#[path = "ledger_saved.rs"]
mod saved;

#[cfg(test)]
#[path = "ledger_tests.rs"]
mod tests;
