//! Warum der Umzug eines Agenten auf ein anderes Konto wartet, und dass es einmal im
//! Protokoll steht.
//!
//! Ein Umzug, der drei Minuten nichts tut und nichts sagt, sieht aus wie ein Fehler. Darum
//! bekommt jeder Grund je Slot eine Zeile, beim ersten Mal und wenn er wechselt, nie je
//! Takt; und die Zeile des Umzugs nennt danach, wie lange er gewartet hat. Wer wegen des
//! Agenten selbst wartet, lässt sich von Hand sofort umziehen („Jetzt wechseln“).

use std::collections::HashMap;

use crate::view::Status;

/// Der Grund, aus dem ein fälliger Umzug noch nicht läuft.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoveWait {
    /// Der Agent ist mitten in einer Antwort.
    Working,
    /// Vor ihm steht eine Rückfrage.
    Asking,
    /// Sein Fenster ist getrennt.
    Lost,
    /// Das Zielkonto ist nicht angemeldet.
    SignedOut,
    /// Er liegt rechts in der Ablage (brachliegend): er zieht erst um, wenn er zurück ist.
    Resting,
}

impl MoveWait {
    /// Der Grund am gezeigten Status der Kachel; `None` = die Antwort ist zu Ende
    /// (`account_rules::turn_over`).
    pub fn of(status: Status) -> Option<MoveWait> {
        match status {
            Status::Thinking => Some(MoveWait::Working),
            Status::Waiting => Some(MoveWait::Asking),
            Status::Lost => Some(MoveWait::Lost),
            Status::Idle | Status::Done | Status::None => None,
        }
    }

    fn why(self) -> &'static str {
        match self {
            MoveWait::Working => "der Agent arbeitet noch",
            MoveWait::Asking => "vor dem Agenten steht eine Rückfrage",
            MoveWait::Lost => "sein Fenster ist getrennt",
            MoveWait::SignedOut => "das Konto ist nicht angemeldet",
            MoveWait::Resting => "er liegt rechts in der Ablage",
        }
    }

    /// Liegt es am Agenten? Nur dann hilft „Jetzt wechseln“.
    pub fn forcible(self) -> bool {
        matches!(self, MoveWait::Working | MoveWait::Asking)
    }

    /// Die Zeile fürs Protokoll: „Agent B28: Umzug auf Privat (a2) wartet, der Agent
    /// arbeitet noch“.
    pub fn line(self, slot: &str, label: &str, id: &str) -> String {
        format!("Agent {slot}: Umzug auf {label} ({id}) wartet, {}", self.why())
    }
}

/// Welcher Umzug gerade warum wartet, und seit wann.
#[derive(Debug, Default)]
pub struct MoveWaits {
    slots: HashMap<String, (MoveWait, f64)>,
}

impl MoveWaits {
    /// Einen wartenden Umzug vermerken. `true` = neu oder aus anderem Grund als bisher:
    /// dann gehört eine Zeile ins Protokoll. Die Wartezeit zählt ab dem ersten Grund.
    pub fn note(&mut self, slot: &str, why: MoveWait, now: f64) -> bool {
        match self.slots.get_mut(slot) {
            Some((before, _)) if *before == why => false,
            Some((before, _)) => {
                *before = why;
                true
            }
            None => {
                self.slots.insert(slot.to_string(), (why, now));
                true
            }
        }
    }

    /// Der Umzug wartet nicht mehr (er läuft, oder das Ziel ging zurück). Liefert, wie
    /// lange (s) er gewartet hat.
    pub fn clear(&mut self, slot: &str, now: f64) -> Option<f64> {
        self.slots.remove(slot).map(|(_, since)| (now - since).max(0.0))
    }

    /// Nur die Slots behalten, die es noch gibt: ein Agent, der ohne das Deck endete,
    /// wartet nicht mehr, und sein Nachfolger im selben Slot beginnt von vorn.
    pub fn keep(&mut self, alive: impl Fn(&str) -> bool) {
        self.slots.retain(|slot, _| alive(slot));
    }

    pub fn reason(&self, slot: &str) -> Option<MoveWait> {
        self.slots.get(slot).map(|(why, _)| *why)
    }
}

/// Der Eintrag im Menü der Kachel, mit dem ein wartender Umzug sofort beginnt. Die
/// laufende Antwort geht dabei verloren, das sagt der Text.
pub fn now_label(lang: crate::i18n::Lang) -> &'static str {
    lang.l("Jetzt wechseln (laufende Antwort geht verloren)", "Switch now (the running reply is lost)")
}

/// Anhang an die Zeile des Umzugs, wenn er gewartet hatte: „, wartete 184 s“.
pub fn waited_text(waited: Option<f64>) -> String {
    waited.map(|s| format!(", wartete {s:.0} s")).unwrap_or_default()
}
