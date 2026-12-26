//! Die Arbeiter eines Chats, der auf den Server umzieht (`to_server.rs`): anhalten
//! (`deck_workers::park`), einpacken, und hier beenden, sobald der Server sie weiterführt.
//!
//! Bis dahin halten sie nur still. Scheitert der Umzug, geht es hier weiter; endet das Deck
//! mittendrin, verfällt der Auftrag nach [`ORDER_S`].

use deck_core::claude::summary_cache::transcript_path;
use deck_core::field::text;
use deck_core::orphans::marker_value;
use deck_core::paths::load_json;
use deck_core::quiet_tile;
use deck_core::worker::args::Spec;
use deck_core::worker::record::{Phase, WorkerRecord};
use deck_services::remote::hub::LinkState;
use deck_services::remote::moving::Member;
use deck_services::worker::files::read_record;
use deck_services::worker::{park, places::Places};

use crate::applog::note;
use crate::deck::Deck;

/// So lange (s) darf ein Arbeiter bei „Sanft“ den angefangenen Schritt noch fertig machen.
const STEP_S: f64 = 300.0;
const STEP_AT_ONCE_S: f64 = 10.0;
/// Danach (s) gilt er als einer, der den Auftrag nicht kennt (Aufseher von vor dem Update).
const DEAF_S: f64 = 20.0;
const ORDER_S: f64 = 300.0;
const RENEW_S: f64 = 60.0;
/// So lange (s) wartet das Deck höchstens darauf, dass der Server sie meldet.
const SEEN_S: f64 = 900.0;

/// Angehaltene Arbeiter eines Umzugs, der noch nicht so weit ist.
#[derive(Debug, Clone, Default)]
pub(crate) struct Held {
    names: Vec<String>,
    hard_at: f64,
    renewed: f64,
}

/// Arbeiter, die der Server übernimmt.
#[derive(Debug, Clone)]
struct Away {
    slot: String,
    names: Vec<String>,
    since: f64,
}

#[derive(Default)]
pub(crate) struct Crew {
    away: Vec<Away>,
    /// Nach dem Start einmal nachgesehen, wer noch auf den Server wartet.
    looked: bool,
}

impl Deck {
    fn worker_places(&self) -> Places {
        Places::under(&self.paths.app_dir)
    }

    /// Arbeiter dieses Chats auf dem Laptop, die noch nicht zu Ende sind.
    pub(crate) fn workers_of(&mut self, slot: &str, now: f64) -> Vec<WorkerRecord> {
        let session = self.states.get(slot).and_then(|s| text(s.get("session_id"))).unwrap_or_default().to_string();
        let shell = self.wt.shell_of(slot).map(|(pid, created)| marker_value(pid, created)).unwrap_or_default();
        let own = |w: &&WorkerRecord| quiet_tile::workers(std::iter::once((&w.owner, w.phase)), &session, &shell) != (0, 0);
        self.quiet.workers.live(now).iter().filter(own).cloned().collect()
    }

    /// Je Takt, solange der Umzug sie braucht. `true` = alle halten still, oder wer es nicht
    /// tut, bleibt hier.
    pub(crate) fn hold_crew(&self, slot: &str, held: &mut Option<Held>, workers: &[WorkerRecord], at_once: bool, now: f64) -> bool {
        if workers.is_empty() && held.is_none() {
            return true;
        }
        let first = held.is_none();
        let h = held.get_or_insert_with(|| Held { hard_at: now + if at_once { STEP_AT_ONCE_S } else { STEP_S }, ..Held::default() });
        let new = workers.iter().any(|w| !h.names.contains(&w.name));
        if new || now - h.renewed >= RENEW_S {
            h.names = workers.iter().map(|w| w.name.clone()).collect();
            h.renewed = now;
            for n in &h.names {
                if let Err(e) = park::ask(&self.worker_places(), n, h.hard_at, Some(now + ORDER_S)) {
                    note(format!("Agent {slot}: Arbeiter {n} nicht anzuhalten ({:?})", e.kind()));
                }
            }
        }
        if first {
            note(format!("Agent {slot}: {} Arbeiter halten für den Umzug an", h.names.len()));
        }
        workers.iter().all(|w| w.parked) || now >= h.hard_at + DEAF_S
    }

    pub(crate) fn release_crew(&self, held: &mut Option<Held>) {
        for n in held.take().into_iter().flat_map(|h| h.names) {
            park::release(&self.worker_places(), &n);
        }
    }

    /// Wer mitkommt, und die Namen derer, die hier bleiben.
    pub(crate) fn pack_crew(&self, workers: &[WorkerRecord]) -> (Vec<Member>, Vec<String>) {
        let places = self.worker_places();
        let done = |n: &String| read_record(&places, n).is_some_and(|r| r.phase == Phase::Done);
        let (mut go, mut stay) = (Vec::new(), Vec::new());
        for w in workers {
            let spec = load_json(&places.spec(&w.name)).and_then(|v| serde_json::from_value::<Spec>(v).ok()).filter(|_| w.parked);
            let transcript = w.session_id.as_deref().and_then(|s| transcript_path(&self.paths.projects_dir, s, Some(&w.cwd)));
            match spec {
                Some(mut spec) if w.session_id.is_none() || transcript.is_some() => {
                    spec.after.retain(|n| !done(n));
                    spec.resume = w.session_id.clone();
                    go.push(Member { spec, transcript });
                }
                _ => stay.push(w.name.clone()),
            }
        }
        (go, stay)
    }

    /// Das Fenster wechselt: `gone` führt der Server weiter, alle anderen arbeiten hier weiter.
    pub(crate) fn hand_over_crew(&mut self, slot: &str, held: &mut Option<Held>, gone: &[String], now: f64) {
        let places = self.worker_places();
        if let Some(h) = held {
            h.names.retain(|n| !gone.contains(n));
        }
        self.release_crew(held);
        if gone.is_empty() {
            return;
        }
        for n in gone {
            let _ = park::ask(&places, n, now, None);
        }
        note(format!("Agent {slot}: {} Arbeiter ziehen mit um ({})", gone.len(), gone.join(", ")));
        self.remote.crew.away.push(Away { slot: slot.into(), names: gone.to_vec(), since: now });
    }

    /// Der Chat blieb doch hier: seine Arbeiter auch.
    pub(crate) fn crew_stays(&mut self, slot: &str) {
        let (back, away) = std::mem::take(&mut self.remote.crew.away).into_iter().partition(|a: &Away| a.slot == slot);
        self.remote.crew.away = away;
        for n in back.into_iter().flat_map(|a: Away| a.names) {
            park::release(&self.worker_places(), &n);
        }
    }

    /// Je Takt: meldet der Server sie, enden sie hier.
    pub(crate) fn drive_crew(&mut self, now: f64) {
        let Some(hub) = self.remote.hub.clone() else { return };
        let places = self.worker_places();
        if !std::mem::replace(&mut self.remote.crew.looked, true) {
            // Das vorige Deck endete, bevor der Server sie meldete.
            let names: Vec<String> = self.quiet.workers.live(now).iter().filter(|w| w.parked && park::for_good(&places, &w.name)).map(|w| w.name.clone()).collect();
            if !names.is_empty() {
                self.remote.crew.away.push(Away { slot: String::new(), names, since: now });
            }
        }
        if self.remote.crew.away.is_empty() {
            return;
        }
        let (there, up) = (hub.workers(), hub.status().link == LinkState::Up);
        let moving: Vec<String> = self.acc.moves.iter().map(|m| m.slot.clone()).collect();
        for a in self.remote.crew.away.iter_mut().filter(|a| !moving.contains(&a.slot)) {
            let late = up && now - a.since > SEEN_S;
            a.names.retain(|n| {
                let over = late || there.iter().any(|w| w.name == *n);
                if over && let Err(e) = park::gone(&places, n) {
                    note(format!("Arbeiter {n}: hier nicht beendet ({:?})", e.kind()));
                    return true;
                }
                !over
            });
        }
        self.remote.crew.away.retain(|a| !a.names.is_empty());
    }
}
