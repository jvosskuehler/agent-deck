//! Wo ein Arbeiter gerade steht: Sitzung, offene Runde, Hintergrundaufgaben, letztes
//! Ergebnis. Daraus folgt, wann der Aufseher stdin schließt und was ein Prozessende heißt.
//!
//! Ein `claude -p` bleibt nach einem `result` am Leben, solange stdin offen ist: laufende
//! Hintergrundaufgaben liefern später eine weitere Runde. Erst wenn keine Runde offen ist
//! und keine Aufgabe mehr läuft, ist der Auftrag fertig.

use super::event::Event;

/// Das letzte `result`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    pub is_error: bool,
    pub subtype: String,
    pub text: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Progress {
    pub session_id: Option<String>,
    pub background: usize,
    /// Eine Runde läuft: Nachricht geschickt oder eine Aufgabe meldete sich fertig.
    pub turn_open: bool,
    pub last: Option<Outcome>,
    /// Ein `rate_limit_event` dieses Prozesses zeigte ein volles Fenster.
    pub limit_hit: bool,
}

/// Was ein Prozessende bedeutet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ending {
    Done,
    /// Fehler, den ein Neustart nicht behebt (Grenze für Runden oder Budget erreicht).
    Failed,
    /// Absturz, Limit oder Fehler der API: mit `--resume` fortsetzen.
    Retry,
}

impl Progress {
    /// Eine Nachricht ging an claude.
    pub fn sent(&mut self) {
        self.turn_open = true;
    }

    /// Ein neuer Prozess beginnt; die Sitzung bleibt, die Runde fängt neu an.
    pub fn restarted(&mut self) {
        self.background = 0;
        self.turn_open = false;
        self.last = None;
        self.limit_hit = false;
    }

    pub fn apply(&mut self, event: &Event) {
        match event {
            Event::Init { session_id } => self.session_id = Some(session_id.clone()),
            Event::Result { is_error, subtype, text } => {
                self.turn_open = false;
                self.last = Some(Outcome { is_error: *is_error, subtype: subtype.clone(), text: text.clone() });
            }
            Event::RateLimit(live) => self.limit_hit |= [live.session, live.week].iter().flatten().any(|w| w.percent >= 100),
            Event::Background { running } => self.background = *running,
            Event::TaskDone => self.turn_open = true,
            _ => {}
        }
    }

    /// Zeit, stdin zu schließen: ein Ergebnis liegt vor, keine Runde offen, nichts im Hintergrund.
    pub fn finished(&self) -> bool {
        self.last.is_some() && !self.turn_open && self.background == 0
    }

    /// Was das Ende des Prozesses heißt.
    pub fn ending(&self) -> Ending {
        self.ending_on(false)
    }

    /// Wie [`Progress::ending`]; `account_due` = das Konto ist laut Auslastung fällig.
    /// Sterben am Limit Hintergrund-Unteragenten, meldet claude danach ein leeres `success`:
    /// das ist kein fertiger Auftrag, sondern ein Limit.
    pub fn ending_on(&self, account_due: bool) -> Ending {
        let empty_at_limit = |o: &Outcome| o.text.trim().is_empty() && (self.limit_hit || account_due);
        match &self.last {
            Some(o) if !o.is_error && self.finished() && !empty_at_limit(o) => Ending::Done,
            Some(o) if o.is_error && o.subtype.starts_with("error_max") => Ending::Failed,
            _ => Ending::Retry,
        }
    }
}
