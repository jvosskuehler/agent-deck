//! Ein Umzug beginnt erst, wenn das Ziel eines Agenten [`SETTLE_S`] lang dasselbe war.
//!
//! Wer den Standard schnell hin und her stellt (oder sich verklickt und gleich zurück),
//! meint nur den letzten Stand. Ohne die Frist begann jeder Zwischenstand einen Umzug,
//! jeder kostet einen Neustart von Claude Code, und der nächste Wechsel holte den Agenten
//! gleich wieder zurück (gemessen 06.12.2026: fünf Wechsel in zwei Sekunden, drei
//! Neustarts desselben Agenten). „Jetzt wechseln“ von Hand wartet nicht.

use std::collections::HashMap;

/// So lange (s) muss das Ziel gleich bleiben.
pub const SETTLE_S: f64 = 2.0;
/// So lange (s) wartet ein Umzug von einem fälligen Konto höchstens auf das Ende der
/// laufenden Antwort; danach scheitern dort bald die Anfragen, die Antwort wird unterbrochen.
pub const DUE_REPLY_WAIT_S: f64 = 60.0;

#[derive(Debug, Default)]
pub struct TargetSettle {
    /// Slot → Ziel, und seit wann es gilt.
    seen: HashMap<String, (String, f64)>,
}

impl TargetSettle {
    /// Ist `target` für `slot` lang genug das Ziel? Ein neues Ziel beginnt die Frist von vorn.
    pub fn settled(&mut self, slot: &str, target: &str, now: f64) -> bool {
        self.held_for(slot, target, now, SETTLE_S)
    }

    /// Wie [`TargetSettle::settled`], mit eigener Frist `secs`.
    pub fn held_for(&mut self, slot: &str, target: &str, now: f64, secs: f64) -> bool {
        match self.seen.get(slot) {
            Some((t, since)) if t == target => now - since >= secs,
            _ => {
                self.seen.insert(slot.to_string(), (target.to_string(), now));
                false
            }
        }
    }

    /// Der Agent soll nicht (mehr) umziehen.
    pub fn forget(&mut self, slot: &str) {
        self.seen.remove(slot);
    }

    /// Nur die Slots behalten, die es noch gibt.
    pub fn keep(&mut self, alive: impl Fn(&str) -> bool) {
        self.seen.retain(|slot, _| alive(slot));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_target_counts_only_after_it_held_for_the_settle_time() {
        let mut s = TargetSettle::default();
        assert!(!s.settled("B1", "a2", 10.0));
        assert!(!s.settled("B1", "a2", 10.0 + SETTLE_S - 0.1));
        assert!(s.settled("B1", "a2", 10.0 + SETTLE_S));
    }

    #[test]
    fn every_change_of_the_target_starts_the_wait_again() {
        let mut s = TargetSettle::default();
        s.settled("B1", "a2", 10.0);
        assert!(!s.settled("B1", "a3", 11.0));
        assert!(!s.settled("B1", "a2", 12.0));
        assert!(!s.settled("B1", "a2", 13.0));
        assert!(s.settled("B1", "a2", 12.0 + SETTLE_S));
    }

    #[test]
    fn a_reply_on_a_due_account_is_waited_for_at_most_a_minute() {
        let mut s = TargetSettle::default();
        assert!(!s.held_for("B1", "a2", 10.0, DUE_REPLY_WAIT_S));
        assert!(!s.held_for("B1", "a2", 10.0 + DUE_REPLY_WAIT_S - 1.0, DUE_REPLY_WAIT_S));
        assert!(s.held_for("B1", "a2", 10.0 + DUE_REPLY_WAIT_S, DUE_REPLY_WAIT_S));
    }

    #[test]
    fn a_slot_that_no_longer_moves_or_exists_starts_from_scratch() {
        let mut s = TargetSettle::default();
        s.settled("B1", "a2", 10.0);
        s.settled("B2", "a2", 10.0);
        s.forget("B1");
        s.keep(|slot| slot != "B2");
        assert!(!s.settled("B1", "a2", 20.0));
        assert!(!s.settled("B2", "a2", 20.0));
    }
}
