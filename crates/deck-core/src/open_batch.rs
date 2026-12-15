//! Mehrere neue Agenten unter EINEM Vorhang öffnen.
//!
//! Ein Vorhang je Klick legt bei schnellen Klicks auf ＋ den ganzen Block jedes Mal um und
//! lüftet dazwischen: fünf Klicks ergaben zwölf sichtbare Zwischenlagen und knapp sieben
//! Sekunden Unruhe (gemessen 06.12.2026 mit `tools/probe`, Ablauf `burst`). Darum sammelt
//! ein Vorhang alle Klicks, die kommen, solange er steht: jeder wird sofort gestartet,
//! gelegt wird einmal, wenn alle Fenster da sind. Was nach [`GATHER_MAX_S`] noch kommt,
//! bekommt den nächsten Vorhang.

/// So lange nimmt ein Vorhang noch neue Klicks an (s ab dem ersten). Danach soll man
/// wieder etwas sehen, auch wenn jemand weiter klickt.
pub const GATHER_MAX_S: f64 = 4.0;
/// So lange wartet der Vorhang höchstens auf das Fenster eines gestarteten Agenten (s).
pub const OPEN_WAIT_S: f64 = 5.0;
/// So lange nach dem letzten Klick bleibt ein fertig gelegter Vorhang noch für den nächsten
/// stehen (s). Am Laptop lag die übernommene Reserve nach 0,39 s, der zweite Klick kam nach
/// 0,45 s: ohne diese Frist sah man 90 ms lang die halbe Lage. Gezählt ab dem Klick, nicht
/// ab dem Fenster: ein Agent, der länger zum Aufgehen braucht, wartet auf niemanden.
pub const FOLLOW_S: f64 = 0.45;

/// Was nach einer fertig gelegten Runde geschieht.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum After {
    /// Ein Klick wartet: noch eine Runde unter demselben Vorhang.
    Again,
    /// Kurz stehen bleiben, ein weiterer Klick ist zu erwarten.
    Hold,
    /// Lüften.
    Lift,
}

/// Nach einer Runde: `since_start` seit dem ersten Klick dieses Vorhangs, `since_click`
/// seit dem letzten gestarteten, `queued` wartende Klicks.
pub fn after_round(since_start: f64, since_click: f64, queued: usize) -> After {
    if since_start >= GATHER_MAX_S {
        return After::Lift;
    }
    if queued > 0 {
        return After::Again;
    }
    if since_click < FOLLOW_S { After::Hold } else { After::Lift }
}

/// Was der Vorhang als Nächstes tut.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Next {
    /// Die wartenden Klicks starten.
    Launch,
    /// Auf Fenster warten, die noch nicht da sind.
    Wait,
    /// Alles da (oder Frist um): legen und lüften.
    Place,
}

#[derive(Debug, Clone)]
struct Launched {
    slot: String,
    at: f64,
    up: bool,
}

/// Die Starts unter einem Vorhang, in Klickreihenfolge.
#[derive(Debug, Clone)]
pub struct OpenBatch {
    started: f64,
    launched: Vec<Launched>,
}

impl OpenBatch {
    pub fn new(now: f64) -> OpenBatch {
        OpenBatch { started: now, launched: Vec::new() }
    }

    /// `slot` wurde eben gestartet.
    pub fn launched(&mut self, slot: &str, now: f64) {
        self.launched.push(Launched { slot: slot.to_string(), at: now, up: false });
    }

    /// Das Fenster von `slot` ist da.
    pub fn appeared(&mut self, slot: &str) {
        for l in self.launched.iter_mut().filter(|l| l.slot == slot) {
            l.up = true;
        }
    }

    /// Alle unter diesem Vorhang gestarteten, in Klickreihenfolge.
    pub fn slots(&self) -> Vec<String> {
        self.launched.iter().map(|l| l.slot.clone()).collect()
    }

    /// Gestartete, deren Fenster noch fehlt.
    pub fn missing(&self) -> Vec<String> {
        self.launched.iter().filter(|l| !l.up).map(|l| l.slot.clone()).collect()
    }

    /// Der zuletzt gestartete Agent, dessen Fenster da ist: er bekommt die Tastatur.
    pub fn last_up(&self) -> Option<&str> {
        self.launched.iter().rev().find(|l| l.up).map(|l| l.slot.as_str())
    }

    /// Nächster Schritt bei `queued` wartenden Klicks.
    pub fn next(&self, now: f64, queued: usize) -> Next {
        if queued > 0 && now - self.started < GATHER_MAX_S {
            return Next::Launch;
        }
        if self.launched.iter().any(|l| !l.up && now - l.at < OPEN_WAIT_S) {
            return Next::Wait;
        }
        Next::Place
    }
}

/// Angeforderte Agenten (`awaited`), von denen jetzt einige leben (`alive`): welche neu da
/// sind und ob `target` (der zuletzt angeklickte) jetzt die Tastatur bekommt. Nur er, und
/// erst wenn er da ist; holte jeder Ankömmling den Fokus, spränge er bei schnellen Klicks
/// zurück auf einen früheren, nachdem der Vorhang den letzten schon nach vorn gelegt hatte.
pub fn arrivals(awaited: &[String], target: Option<&str>, alive: &[String]) -> (Vec<String>, bool) {
    let up: Vec<String> = awaited.iter().filter(|s| alive.contains(s)).cloned().collect();
    let focus = target.is_some_and(|t| up.iter().any(|s| s == t));
    (up, focus)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &[&str]) -> Vec<String> {
        s.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn only_the_last_clicked_agent_takes_the_focus_when_it_arrives() {
        let awaited = v(&["A1", "A2", "A3"]);
        assert_eq!(arrivals(&awaited, Some("A3"), &v(&["A1"])), (v(&["A1"]), false), "A1 ist da, der Fokus wartet auf A3");
        assert_eq!(arrivals(&awaited, Some("A3"), &v(&["A0", "A2", "A3"])), (v(&["A2", "A3"]), true));
        assert_eq!(arrivals(&v(&["A1"]), None, &v(&["A1"])), (v(&["A1"]), false), "A3 hatte den Fokus schon");
    }

    #[test]
    fn clicks_that_come_while_the_curtain_stands_are_launched_under_it() {
        let mut b = OpenBatch::new(0.0);
        assert_eq!(b.next(0.0, 1), Next::Launch);
        b.launched("A1", 0.0);
        assert_eq!(b.next(0.3, 0), Next::Wait, "A1 hat noch kein Fenster");
        assert_eq!(b.next(0.4, 1), Next::Launch, "zweiter Klick kommt dazu");
        b.launched("A2", 0.4);
        b.appeared("A1");
        assert_eq!(b.next(0.6, 0), Next::Wait, "A2 fehlt noch");
        b.appeared("A2");
        assert_eq!(b.next(0.9, 0), Next::Place, "alle da: einmal legen");
    }

    #[test]
    fn the_curtain_stops_taking_clicks_after_the_gather_time() {
        let mut b = OpenBatch::new(0.0);
        b.launched("A1", 0.0);
        b.appeared("A1");
        assert_eq!(b.next(GATHER_MAX_S + 0.1, 3), Next::Place, "die übrigen bekommen den nächsten Vorhang");
    }

    #[test]
    fn a_window_that_never_comes_does_not_hold_the_curtain_forever() {
        let mut b = OpenBatch::new(0.0);
        b.launched("A1", 0.0);
        assert_eq!(b.next(OPEN_WAIT_S - 0.1, 0), Next::Wait);
        assert_eq!(b.next(OPEN_WAIT_S + 0.1, 0), Next::Place);
        assert_eq!(b.missing(), ["A1"]);
    }

    #[test]
    fn the_last_clicked_agent_with_a_window_gets_the_keyboard() {
        let mut b = OpenBatch::new(0.0);
        for s in ["A1", "A2", "A3"] {
            b.launched(s, 0.0);
        }
        b.appeared("A1");
        b.appeared("A2");
        assert_eq!(b.last_up(), Some("A2"), "A3 kam nicht");
        b.appeared("A3");
        assert_eq!(b.last_up(), Some("A3"));
    }

    #[test]
    fn a_laid_curtain_waits_for_a_click_that_follows_closely_but_not_for_a_slow_window() {
        assert_eq!(after_round(0.39, 0.39, 0), After::Hold, "Reserve lag schon, der zweite Klick kommt gleich");
        assert_eq!(after_round(0.45, 0.45, 1), After::Again);
        assert_eq!(after_round(1.2, 1.2, 0), After::Lift, "ein langsames Fenster hat seine Frist schon verbraucht");
    }

    #[test]
    fn clicks_after_the_gather_time_get_the_next_curtain() {
        assert_eq!(after_round(GATHER_MAX_S, 0.1, 2), After::Lift);
    }
}

