//! Die lebenden Arbeiter für die Kacheln: alle paar Sekunden ein Blick in den Ordner,
//! gelesen wird nur, was sich geändert hat.

use std::collections::HashMap;
use std::fs;
use std::time::SystemTime;

use deck_core::worker::record::{Proc, WorkerRecord};

use super::files::read_record;
use super::places::Places;

/// Abstand (s) zweier Blicke; so träge darf die Zahl auf der Kachel sein.
const EVERY_S: f64 = 2.0;

pub struct WorkerWatch {
    places: Places,
    alive: fn(Proc) -> bool,
    looked: f64,
    seen: HashMap<String, (SystemTime, Option<WorkerRecord>)>,
    live: Vec<WorkerRecord>,
}

fn runs(p: Proc) -> bool {
    deck_win::procs::process_start(p.pid) == Some(p.started)
}

impl WorkerWatch {
    pub fn new(places: Places) -> WorkerWatch {
        WorkerWatch::with_alive(places, runs)
    }

    pub fn with_alive(places: Places, alive: fn(Proc) -> bool) -> WorkerWatch {
        WorkerWatch { places, alive, looked: f64::NEG_INFINITY, seen: HashMap::new(), live: Vec::new() }
    }

    /// Alle Arbeiter, die noch nicht zu Ende sind und deren Aufseher lebt.
    pub fn live(&mut self, now: f64) -> &[WorkerRecord] {
        if (now - self.looked).abs() >= EVERY_S {
            self.looked = now;
            self.look();
        }
        &self.live
    }

    fn look(&mut self) {
        let mut seen = HashMap::new();
        for e in fs::read_dir(&self.places.workers).into_iter().flatten().flatten() {
            let file = e.file_name().to_string_lossy().into_owned();
            let Some(name) = file.strip_suffix(".json").filter(|n| !n.contains('.')) else { continue };
            let Some(at) = e.metadata().ok().and_then(|m| m.modified().ok()) else { continue };
            let entry = match self.seen.remove(name) {
                Some(old) if old.0 == at => old,
                _ => (at, read_record(&self.places, name)),
            };
            seen.insert(name.to_string(), entry);
        }
        self.seen = seen;
        let alive = self.alive;
        self.live = self.seen.values().filter_map(|(_, r)| r.as_ref()).filter(|r| !r.phase.is_final() && r.supervisor.is_some_and(alive)).cloned().collect();
    }
}

#[cfg(test)]
mod tests {
    use deck_core::worker::record::Phase;

    use super::super::files::write_record;
    use super::*;

    fn worker(name: &str, phase: Phase, pid: u32) -> WorkerRecord {
        WorkerRecord { name: name.into(), phase, supervisor: Some(Proc { pid, started: 1 }), ..Default::default() }
    }

    #[test]
    fn only_unfinished_workers_with_a_living_supervisor_count_and_a_finished_one_leaves() {
        let dir = tempfile::tempdir().unwrap();
        let places = Places::under(dir.path());
        for r in [worker("a", Phase::Running, 1), worker("b", Phase::Done, 1), worker("c", Phase::Running, 2)] {
            write_record(&places, &r).unwrap();
        }
        fs::write(places.spec("a"), "{}").unwrap();
        let mut w = WorkerWatch::with_alive(places.clone(), |p| p.pid == 1);
        let names = |l: &[WorkerRecord]| l.iter().map(|r| r.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(w.live(0.0)), ["a"]);
        write_record(&places, &worker("a", Phase::Done, 1)).unwrap();
        assert_eq!(names(w.live(1.0)), ["a"], "erst beim nächsten Blick");
        assert!(w.live(2.5).is_empty());
    }
}
