//! `deck-report progress …`: der Agent sagt seine Arbeit als gewichtete Schritte an und
//! hakt sie ab. Geschrieben wird `state\<slot>.progress` (Format und Rechnung:
//! `deck_core::standby_progress`), die Standby-Ablage zeigt daraus Balken und Restzeit.
//!
//! Den Aufruf tippt ein Modell, kein Mensch: jede Eingabe wird so weit wie möglich
//! verstanden, nichts endet mit Fehler, und die eine Zeile Antwort sagt, was vermerkt
//! wurde oder warum nichts.

use deck_core::paths::{load_json, progress_path, save_json};
use deck_core::standby_progress::{MAX_NAME, MAX_STEPS, Progress, Step, parse, to_json};
use deck_core::text::take_chars;

use crate::env::HookEnv;

const USAGE: &str = "progress: usage: plan \"<step>:<weight>\" ... | done <number or name> ... | now <number or name> | clear";
const NO_STEP: &str = "progress: no such step, nothing changed";

/// `"Tests:3"` → („Tests“, 3). Ohne Gewicht, oder mit einem, das keine positive Zahl ist,
/// zählt der Schritt einfach (ein Name darf selbst Doppelpunkte enthalten). Leerer Name:
/// kein Schritt.
pub fn parse_step(arg: &str) -> Option<Step> {
    let (name, weight) = match arg.rsplit_once(':') {
        Some((head, tail)) => match tail.trim().replace(',', ".").parse::<f64>() {
            Ok(w) if w.is_finite() && w > 0.0 => (head, w),
            Ok(_) => (head, 1.0),
            Err(_) => (arg, 1.0),
        },
        None => (arg, 1.0),
    };
    let name = take_chars(name.trim(), MAX_NAME).trim_end();
    (!name.is_empty()).then(|| Step { name: name.to_string(), weight, done: false, done_at: None })
}

/// Welchen Schritt meint ein Argument: seine Nummer (ab 1) oder sein Name (ohne
/// Groß/klein, ganz). Eine Zahl ist immer eine Nummer.
fn find_step(p: &Progress, arg: &str) -> Option<usize> {
    let arg = arg.trim().trim_start_matches('#');
    if let Ok(n) = arg.parse::<usize>() {
        return n.checked_sub(1).filter(|i| *i < p.steps.len());
    }
    let want = arg.to_lowercase();
    p.steps.iter().position(|s| s.name.to_lowercase() == want)
}

fn plan(args: &[String], now: f64) -> Option<Progress> {
    let steps: Vec<Step> = args.iter().filter_map(|a| parse_step(a)).take(MAX_STEPS).collect();
    (!steps.is_empty()).then_some(Progress { started: now, updated: now, steps, current: None })
}

fn done(p: &mut Progress, args: &[String], now: f64) -> Option<String> {
    let mut hit: Vec<usize> = args.iter().filter_map(|a| find_step(p, a)).collect();
    hit.sort_unstable();
    hit.dedup();
    if hit.is_empty() {
        return None;
    }
    for i in &hit {
        let s = &mut p.steps[*i];
        // Ein zweites Abhaken verschiebt den Zeitpunkt nicht.
        if !s.done {
            s.done = true;
            s.done_at = Some(now);
        }
    }
    if p.current.is_some_and(|c| p.steps[c].done) {
        p.current = None;
    }
    let numbers: Vec<String> = hit.iter().map(|i| (i + 1).to_string()).collect();
    let finished = p.steps.iter().filter(|s| s.done).count();
    Some(format!("progress: step {} done ({finished} of {})", numbers.join(", "), p.steps.len()))
}

fn now_at(p: &mut Progress, args: &[String]) -> Option<String> {
    let i = args.first().and_then(|a| find_step(p, a))?;
    p.current = Some(i);
    Some(format!("progress: now at step {} of {}", i + 1, p.steps.len()))
}

/// Ein Lauf; `args` sind die Argumente nach `progress`. Rückgabe: die eine Zeile für
/// stdout. Ohne Slot wird nichts geschrieben, bei unverständlicher Eingabe bleibt die
/// Datei, wie sie ist.
pub fn run(args: &[String], env: &HookEnv) -> String {
    let Some(slot) = env.resolve_slot() else {
        return "progress: not an Agent Deck session, nothing recorded".into();
    };
    let path = progress_path(&env.state_dir, &slot);
    let Some((cmd, rest)) = args.split_first() else {
        return USAGE.into();
    };
    let cmd = cmd.trim().to_lowercase();
    let write = |p: &Progress, said: String| match save_json(&path, &to_json(p)) {
        Ok(()) => said,
        Err(_) => "progress: could not write, nothing recorded".into(),
    };
    match cmd.as_str() {
        "plan" => match plan(rest, env.now) {
            Some(p) => write(&p, format!("progress: plan with {} steps recorded", p.steps.len())),
            None => "progress: no steps given, nothing recorded".into(),
        },
        "clear" => match std::fs::remove_file(&path) {
            Ok(()) => "progress: plan cleared".into(),
            Err(_) => "progress: no plan to clear".into(),
        },
        "done" | "now" => {
            let Some(mut p) = load_json(&path).as_ref().and_then(parse) else {
                return "progress: no plan recorded, start with: progress plan \"<step>:<weight>\" ...".into();
            };
            let said = if cmd == "done" { done(&mut p, rest, env.now) } else { now_at(&mut p, rest) };
            match said {
                Some(said) => {
                    p.updated = env.now;
                    write(&p, said)
                }
                None => NO_STEP.into(),
            }
        }
        _ => USAGE.into(),
    }
}
