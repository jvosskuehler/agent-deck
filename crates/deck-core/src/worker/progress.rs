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
    /// Mitten in der Runde kam eine Nachricht oder das Ende einer Aufgabe. Ob claude sie noch in
    /// dieser Runde liest oder danach eine eigene beginnt, zeigt erst das nächste `init`.
    pub may_follow: bool,
    pub last: Option<Outcome>,
    /// Ein `rate_limit_event` dieses Prozesses zeigte ein volles Fenster.
    pub limit_hit: bool,
    /// Begonnene Werkzeuge, deren Ergebnis noch fehlt.
    pub open_tools: usize,
    /// Zwischen zwei Schritten: das letzte Ergebnis ist da, die nächste Antwort noch nicht.
    pub between_steps: bool,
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
        self.may_follow |= self.turn_open;
        self.turn_open = true;
    }

    /// Nach dem Ergebnis kam lange genug keine weitere Runde ([`super::rules::NEXT_TURN_S`]).
    pub fn none_followed(&mut self) {
        self.may_follow = false;
    }

    /// Ein neuer Prozess beginnt; die Sitzung bleibt, die Runde fängt neu an.
    pub fn restarted(&mut self) {
        self.background = 0;
        (self.turn_open, self.may_follow) = (false, false);
        self.last = None;
        self.limit_hit = false;
        (self.open_tools, self.between_steps) = (0, false);
    }

    /// Lässt sich claude hier beenden, ohne dass angefangene Arbeit verloren geht?
    pub fn at_rest(&self) -> bool {
        self.background == 0 && self.open_tools == 0 && (self.between_steps || !(self.turn_open || self.may_follow))
    }

    pub fn apply(&mut self, event: &Event) {
        match event {
            // Jede Runde beginnt mit einem `init`, auch die, die claude sich selbst gibt.
            Event::Init { session_id } => {
                self.session_id = Some(session_id.clone());
                self.turn_open = true;
            }
            Event::Assistant { tools, .. } => {
                self.open_tools += tools;
                self.between_steps = false;
            }
            Event::ToolsDone(n) => {
                self.open_tools = self.open_tools.saturating_sub(*n);
                self.between_steps = self.open_tools == 0;
            }
            Event::Result { is_error, subtype, text } => {
                self.turn_open = false;
                (self.open_tools, self.between_steps) = (0, false);
                self.last = Some(Outcome { is_error: *is_error, subtype: subtype.clone(), text: text.clone() });
            }
            Event::RateLimit(live) => self.limit_hit |= [live.session, live.week].iter().flatten().any(|w| w.percent >= 100),
            Event::Background { running } => self.background = *running,
            Event::TaskDone => self.sent(),
            _ => {}
        }
    }

    /// Ein Ergebnis liegt vor, keine Runde offen, nichts im Hintergrund.
    fn quiet(&self) -> bool {
        self.last.is_some() && !self.turn_open && self.background == 0
    }

    /// Zeit, stdin zu schließen: alles ruht, und es kann auch keine Runde mehr folgen.
    pub fn finished(&self) -> bool {
        self.quiet() && !self.may_follow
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
            Some(o) if !o.is_error && self.quiet() && !empty_at_limit(o) => Ending::Done,
            Some(o) if o.is_error && o.subtype.starts_with("error_max") => Ending::Failed,
            _ => Ending::Retry,
        }
    }
}
