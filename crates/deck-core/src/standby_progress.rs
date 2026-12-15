//! Angesagter Fortschritt eines Agenten: Datei `state\<slot>.progress` und was die
//! Standby-Ablage daraus zeigt.
//!
//! Der Agent sagt seine Arbeit einmal als gewichtete Schritte an und hakt sie ab
//! (`deck-report progress …`, `deck-hooks`). Der rohe Balken (Gewicht der erledigten
//! Schritte) läuft der Zeit voraus: die ersten Schritte sind meist die kurzen. Gezeigt
//! wird darum der berichtigte Wert.
//!
//! Format (Vertrag mit dem Hook, `docs/DATEIEN.md`):
//! `{"started": s, "updated": s, "steps": [{"name", "weight", "done", "done_at"}], "current": null | Index}`.

use serde_json::{Value, json};

use crate::field::{flag, number, text};
use crate::standby_view::{StandbyPlan, StandbySegment};
use crate::text::take_chars;

/// Mehr Schritte nimmt der Hook nicht an und die Karte nicht auf.
pub const MAX_STEPS: usize = 12;
/// Länge eines Schrittnamens in Zeichen.
pub const MAX_NAME: usize = 60;

/// Steigung und Sockel der Berichtigung: wahrer Zeitanteil ≈ `SLOPE` × Balken + `OFFSET`
/// (Prozentpunkte). Aus 29 gemessenen Läufen, wird noch verfeinert.
pub const CORRECTION_SLOPE: f64 = 0.68;
pub const CORRECTION_OFFSET: f64 = 9.2;

/// Ab so vielen Minuten steht die Restzeit in Stunden.
const HOURS_ABOVE_MIN: f64 = 90.0;

#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub name: String,
    /// Erwarteter Zeitanteil, relativ zu den anderen Schritten; immer > 0.
    pub weight: f64,
    pub done: bool,
    pub done_at: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Progress {
    pub started: f64,
    pub updated: f64,
    pub steps: Vec<Step>,
    /// Vom Agenten genannter aktueller Schritt (Index ab 0).
    pub current: Option<usize>,
}

fn valid_weight(w: Option<f64>) -> f64 {
    w.filter(|w| w.is_finite() && *w > 0.0).unwrap_or(1.0)
}

/// Tolerant lesen: ein Feld mit falschem Typ gilt als fehlend. `None`, wenn es keine
/// Schritte gibt oder ein Schritt kein Objekt ist (dann stimmten die Nummern nicht mehr).
pub fn parse(v: &Value) -> Option<Progress> {
    let raw = v.get("steps")?.as_array()?;
    let mut steps = Vec::new();
    for s in raw.iter().take(MAX_STEPS) {
        let o = s.as_object()?;
        steps.push(Step {
            name: take_chars(text(o.get("name")).unwrap_or_default().trim(), MAX_NAME).to_string(),
            weight: valid_weight(number(o.get("weight"))),
            done: flag(o.get("done")),
            done_at: number(o.get("done_at")),
        });
    }
    if steps.is_empty() {
        return None;
    }
    let current = v.get("current").and_then(Value::as_u64).and_then(|i| usize::try_from(i).ok()).filter(|i| *i < steps.len());
    Some(Progress { started: number(v.get("started")).unwrap_or(0.0), updated: number(v.get("updated")).unwrap_or(0.0), steps, current })
}

/// Die Datei, wie der Hook sie schreibt (Gegenstück zu [`parse`]).
pub fn to_json(p: &Progress) -> Value {
    let steps: Vec<Value> =
        p.steps.iter().map(|s| json!({"name": s.name, "weight": s.weight, "done": s.done, "done_at": s.done_at})).collect();
    json!({"started": p.started, "updated": p.updated, "steps": steps, "current": p.current})
}

/// Der Schritt, an dem gearbeitet wird: der genannte, solange er offen ist, sonst der
/// erste offene. `None`: alles erledigt.
pub fn current_step(p: &Progress) -> Option<usize> {
    p.current.filter(|i| p.steps.get(*i).is_some_and(|s| !s.done)).or_else(|| p.steps.iter().position(|s| !s.done))
}

/// Roher Balken: Gewicht der erledigten Schritte am Ganzen, in Prozent.
pub fn raw_percent(p: &Progress) -> f64 {
    if p.steps.iter().all(|s| s.done) {
        return if p.steps.is_empty() { 0.0 } else { 100.0 };
    }
    let total: f64 = p.steps.iter().map(|s| s.weight).sum();
    let done: f64 = p.steps.iter().filter(|s| s.done).map(|s| s.weight).sum();
    if total > 0.0 { done / total * 100.0 } else { 0.0 }
}

/// Berichtigter Balken: 0, solange nichts erledigt ist, 100, wenn alles erledigt ist,
/// dazwischen die Messgerade, nie unter 1 und nie über 99 (ein offener Schritt ist nicht
/// „fertig“).
pub fn corrected_percent(raw: f64) -> f64 {
    if raw.is_nan() || raw <= 0.0 {
        0.0
    } else if raw >= 100.0 {
        100.0
    } else {
        (CORRECTION_SLOPE * raw + CORRECTION_OFFSET).clamp(1.0, 99.0)
    }
}

/// „noch etwa 40 min“ aus dem bisherigen Tempo; leer, solange nichts erledigt ist, wenn
/// alles erledigt ist oder der Beginn fehlt.
fn rest_text(p: &Progress, corrected: f64, now: f64, english: bool) -> String {
    let elapsed = now - p.started;
    if corrected <= 0.0 || corrected >= 100.0 || p.started <= 0.0 || elapsed.is_nan() || elapsed <= 0.0 {
        return String::new();
    }
    let minutes = (elapsed * (100.0 - corrected) / corrected / 60.0).round().max(1.0);
    match (minutes > HOURS_ABOVE_MIN, english) {
        (true, false) => format!("noch etwa {} Std.", (minutes / 60.0).round()),
        (true, true) => format!("about {} h left", (minutes / 60.0).round()),
        (false, false) => format!("noch etwa {minutes} min"),
        (false, true) => format!("about {minutes} min left"),
    }
}

/// Plan für die Info-Karte und der berichtigte Wert für den Streifen auf der Marke.
pub fn view(p: &Progress, now: f64, english: bool) -> (StandbyPlan, u8) {
    let cur = current_step(p);
    let corrected = corrected_percent(raw_percent(p));
    let shown = corrected.round() as u8;
    let segments = p
        .steps
        .iter()
        .enumerate()
        .map(|(i, s)| StandbySegment {
            share: (s.weight * 100.0).round().clamp(1.0, 1_000_000.0) as u32,
            state: if s.done { "done" } else if cur == Some(i) { "current" } else { "open" }.into(),
        })
        .collect();
    // An den Enden ist der Wert genau, dazwischen eine Schätzung.
    let percent = match (shown, english) {
        (0 | 100, _) => format!("{shown} %"),
        (_, false) => format!("etwa {shown} %"),
        (_, true) => format!("about {shown} %"),
    };
    let count = match (cur, english) {
        (Some(i), false) => format!("Schritt {} von {}", i + 1, p.steps.len()),
        (Some(i), true) => format!("step {} of {}", i + 1, p.steps.len()),
        (None, false) => "fertig".into(),
        (None, true) => "done".into(),
    };
    let plan = StandbyPlan {
        step: cur.map(|i| p.steps[i].name.clone()).unwrap_or_default(),
        rest: rest_text(p, corrected, now, english),
        percent,
        count,
        segments,
    };
    (plan, shown)
}

#[cfg(test)]
#[path = "standby_progress_tests.rs"]
mod tests;
