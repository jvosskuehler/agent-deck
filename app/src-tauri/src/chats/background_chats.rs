//! Ein Chat, den Claude Code in den Hintergrund gelegt hat, endet nicht mit seinem Fenster,
//! und `claude --resume` lehnt ihn ab, solange er läuft. Vor einem Umzug oder
//! Modellwechsel beendet das Deck ihn darum erst (`deck_services::background`).

use std::sync::{Arc, Mutex};

use crate::applog::note;
use crate::deck::Deck;

/// Das Ergebnis von `claude stop`, sobald es da ist.
pub type StopResult = Arc<Mutex<Option<Result<(), String>>>>;

/// Scheiterte das Beenden, so lange (s) kein neuer Versuch.
const RETRY_STOP_S: f64 = 60.0;

impl Deck {
    /// Unmittelbar vor einem Neustart fragen. `true` = noch nicht: der Chat wird gerade
    /// beendet (im nächsten Takt wieder fragen) oder ließ sich nicht beenden.
    pub(crate) fn background_holds(&mut self, slot: &str, now: f64) -> bool {
        if !self.accounts_enabled() || self.on_server(slot) {
            return false;
        }
        if let Some(cell) = self.acc.stopping.get(slot).cloned() {
            let Some(result) = cell.lock().unwrap_or_else(|e| e.into_inner()).take() else { return true };
            self.acc.stopping.remove(slot);
            return match result {
                Ok(()) => {
                    note(format!("Agent {slot}: Hintergrund-Chat beendet, der Neustart geht weiter"));
                    false
                }
                Err(why) => {
                    note(format!("Agent {slot}: Hintergrund-Chat ließ sich nicht beenden ({why}), nächster Versuch in {RETRY_STOP_S:.0} s"));
                    self.acc.retry_after.insert(slot.to_string(), now + RETRY_STOP_S);
                    true
                }
            };
        }
        let Some(sid) = self.session_to_resume(slot) else { return false };
        let Some(job) = self.acc.background.find(&self.paths.claude_dir(), &sid) else { return false };
        note(format!("Agent {slot}: Chat läuft im Hintergrund (Job {}), wird vor dem Neustart beendet", job.id));
        let cell = StopResult::default();
        self.acc.stopping.insert(slot.to_string(), cell.clone());
        self.acc.background.stop(job, Box::new(move |r| *cell.lock().unwrap_or_else(|e| e.into_inner()) = Some(r)));
        true
    }
}
