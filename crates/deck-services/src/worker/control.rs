//! Die Befehle von `deck-worker` außer dem Aufseher selbst: start, wait, status, list,
//! stop, switch, send. Prozesse werden nur über gemerkte PID samt Startzeit angefasst.

use std::fs;
use std::io;
use std::path::Path;

use deck_core::paths::save_json;
use deck_core::worker::args::Spec;
use deck_core::worker::record::{Phase, Proc, WorkerRecord};
use serde_json::{Value, json};

use super::files::{all_records, read_record, remove_run_files, write_record};
use super::places::Places;
use super::sys::{Clock, Links};

pub trait Procs {
    /// Lebt genau dieser Prozess noch (PID und Startzeit)?
    fn alive(&self, p: Proc) -> bool;
    /// Diesen Prozess samt Kindern beenden, nur wenn PID und Startzeit stimmen.
    fn kill(&self, p: Proc) -> io::Result<()>;
    /// `deck-worker supervise <name>` losgelöst starten.
    fn spawn_supervisor(&self, name: &str) -> io::Result<Proc>;
}

pub struct Control<'a> {
    pub places: &'a Places,
    pub procs: &'a dyn Procs,
    pub links: &'a dyn Links,
    pub clock: &'a dyn Clock,
}

/// Ausgabe und Exit-Code eines Befehls.
pub type Reply = (i32, String);

fn line(rec: &WorkerRecord, now: f64) -> String {
    let age = rec.last_event_at.map_or("-".into(), |t| format!("{:.0}s", now - t));
    format!(
        "{:<20} {:<8} konto={:<6} neustarts={} wechsel={} letztes={} vor {}",
        rec.name,
        rec.phase.name(),
        rec.account,
        rec.restarts,
        rec.switches,
        rec.last_event.as_deref().unwrap_or("-"),
        age
    )
}

impl Control<'_> {
    fn live(&self, rec: &WorkerRecord) -> bool {
        rec.supervisor.is_some_and(|p| self.procs.alive(p))
    }

    pub fn start(&self, mut spec: Spec, prompt: String) -> io::Result<String> {
        if let Some(old) = read_record(self.places, &spec.name).filter(|r| !r.phase.is_final() && self.live(r)) {
            return Err(io::Error::other(format!("Arbeiter {} läuft schon ({})", old.name, old.phase.name())));
        }
        let cwd = fs::canonicalize(&spec.cwd).map_err(|e| io::Error::other(format!("--cwd: {e}")))?;
        spec.cwd = cwd.to_string_lossy().trim_start_matches(r"\\?\").to_string();
        spec.prompt = prompt;
        remove_run_files(self.places, &spec.name);
        for stale in [self.places.result(&spec.name), self.places.events(&spec.name)] {
            let _ = fs::remove_file(stale);
        }
        save_json(&self.places.spec(&spec.name), &serde_json::to_value(&spec).map_err(io::Error::other)?)?;
        let sup = self.procs.spawn_supervisor(&spec.name)?;
        let now = self.clock.now();
        let rec = WorkerRecord { name: spec.name.clone(), supervisor: Some(sup), cwd: spec.cwd.clone(), started_at: now, updated_at: now, ..WorkerRecord::default() };
        if read_record(self.places, &spec.name).is_none_or(|r| r.supervisor != Some(sup)) {
            write_record(self.places, &rec)?;
        }
        Ok(format!("{}\n{}", spec.name, self.places.record(&spec.name).display()))
    }

    pub fn wait(&self, name: &str, timeout: Option<f64>) -> Reply {
        let until = timeout.map(|t| self.clock.now() + t);
        loop {
            let Some(rec) = read_record(self.places, name) else { return (1, format!("Arbeiter {name} unbekannt")) };
            let rec = if rec.phase.is_final() || self.live(&rec) { rec } else { self.orphaned(rec) };
            if rec.phase.is_final() {
                let text = fs::read_to_string(self.places.result(name)).unwrap_or_default();
                let note = rec.error.map(|e| format!("\n[{}: {e}]", rec.phase.name())).unwrap_or_default();
                return (rec.phase.exit_code(), format!("{text}{note}"));
            }
            if until.is_some_and(|u| self.clock.now() >= u) {
                return (124, format!("Zeit abgelaufen, Arbeiter {name} ist {}", rec.phase.name()));
            }
            self.clock.sleep(1.0);
        }
    }

    pub fn status(&self, name: &str, json: bool) -> Reply {
        match read_record(self.places, name) {
            Some(rec) if json => (0, rec.to_json().to_string()),
            Some(rec) => (0, line(&rec, self.clock.now())),
            None => (1, format!("Arbeiter {name} unbekannt")),
        }
    }

    pub fn list(&self, json: bool) -> Reply {
        self.sweep();
        let all = all_records(self.places);
        if json {
            return (0, Value::Array(all.iter().map(WorkerRecord::to_json).collect()).to_string());
        }
        let now = self.clock.now();
        (0, all.iter().map(|r| line(r, now)).collect::<Vec<_>>().join("\n"))
    }

    /// Verwaiste Arbeiter (Aufseher tot) auf `failed`, ihre und herrenlose Slots weg.
    pub fn sweep(&self) {
        let mut kept = Vec::new();
        for rec in all_records(self.places) {
            if rec.phase.is_final() {
                continue;
            }
            if self.live(&rec) {
                kept.push(rec.name.clone());
            } else {
                self.orphaned(rec);
            }
        }
        let Ok(dir) = fs::read_dir(&self.places.slots) else { return };
        for e in dir.flatten() {
            if !kept.iter().any(|k| *k == e.file_name().to_string_lossy()) {
                let _ = self.links.remove(&e.path());
            }
        }
    }

    fn orphaned(&self, mut rec: WorkerRecord) -> WorkerRecord {
        // Ein claude ohne Aufseher schreibt weiter durch den Slot; nähme man die Junction
        // vorher weg, legte es dort einen echten Ordner `projects` an.
        if let Some(claude) = rec.claude.filter(|p| self.procs.alive(*p)) {
            let _ = self.procs.kill(claude);
        }
        self.end(&mut rec, Phase::Failed, Some("Aufseher lebt nicht mehr"));
        rec
    }

    fn end(&self, rec: &mut WorkerRecord, phase: Phase, why: Option<&str>) {
        let _ = self.links.remove(&self.places.slot(&rec.name));
        remove_run_files(self.places, &rec.name);
        rec.phase = phase;
        rec.error = why.map(String::from).or(rec.error.take());
        rec.claude = None;
        rec.ended_at = Some(self.clock.now());
        rec.updated_at = self.clock.now();
        let _ = write_record(self.places, rec);
    }

    pub fn stop(&self, name: &str) -> Reply {
        let Some(mut rec) = read_record(self.places, name) else { return (1, format!("Arbeiter {name} unbekannt")) };
        if rec.phase.is_final() {
            return (0, format!("Arbeiter {name} ist schon {}", rec.phase.name()));
        }
        // Erst den Aufseher, sonst startete er claude gleich wieder.
        let kills: Vec<String> =
            [rec.supervisor, rec.claude].into_iter().flatten().filter(|p| self.procs.alive(*p)).filter_map(|p| self.procs.kill(p).err().map(|e| e.to_string())).collect();
        if !kills.is_empty() {
            return (1, format!("Beenden gescheitert: {}", kills.join("; ")));
        }
        self.end(&mut rec, Phase::Stopped, None);
        (0, format!("Arbeiter {name} gestoppt"))
    }

    fn running(&self, name: &str) -> Result<WorkerRecord, Reply> {
        match read_record(self.places, name) {
            Some(r) if !r.phase.is_final() && self.live(&r) => Ok(r),
            Some(r) => Err((1, format!("Arbeiter {name} läuft nicht ({})", r.phase.name()))),
            None => Err((1, format!("Arbeiter {name} unbekannt"))),
        }
    }

    pub fn switch(&self, name: &str, to: Option<String>) -> Reply {
        let before = match self.running(name) {
            Ok(r) => r,
            Err(reply) => return reply,
        };
        if let Err(e) = save_json(&self.places.switch_request(name), &json!({"to": to})) {
            return (1, e.to_string());
        }
        for _ in 0..15 {
            self.clock.sleep(1.0);
            if !self.places.switch_request(name).exists() {
                break;
            }
        }
        let after = read_record(self.places, name).unwrap_or_default();
        if after.switches > before.switches {
            (0, format!("{name}: {} -> {}", before.account, after.account))
        } else {
            (1, format!("{name}: kein Wechsel, bleibt auf {}", after.account))
        }
    }

    pub fn send(&self, name: &str, text: &str) -> Reply {
        if let Err(reply) = self.running(name) {
            return reply;
        }
        let file = self.places.inbox(name).join(format!("{:020}.json", (self.clock.now() * 1e6) as u64));
        match save_json(&file, &json!({"text": text})) {
            Ok(()) => (0, format!("Nachricht an {name} abgelegt")),
            Err(e) => (1, e.to_string()),
        }
    }
}

/// Den Auftrag aus Datei oder Text lesen.
pub fn prompt_text(file: Option<&Path>, text: Option<&str>) -> io::Result<String> {
    match (file, text) {
        (Some(f), _) => fs::read_to_string(f),
        (None, Some(t)) => Ok(t.to_string()),
        (None, None) => Err(io::Error::other("kein Auftrag")),
    }
}
