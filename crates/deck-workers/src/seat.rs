//! Platz und Konto eines Arbeiters. Alle Aufseher vergeben sie unter einer Sperre und
//! lesen dabei die Zustandsdateien der anderen (Regeln: `deck_core::worker::admission`).

use std::fs::{self, File};

use deck_core::account_choice::Choice;
use deck_core::worker::admission::{Gate, account, gate, loads};
use deck_core::worker::record::{Phase, WorkerRecord};
use deck_core::worker::rules::wait_seconds;
use serde_json::json;

use super::files::all_records;
use super::places::Places;
use super::supervise::{Supervisor, model_room};
use super::sys::AccountInfo;

/// So oft fragt ein Arbeiter in der Schlange nach.
const QUEUE_POLL_S: f64 = 5.0;

/// Gilt, bis der Rückgabewert fällt; das System löst sie auch beim Ende des Prozesses.
/// `None` = nicht zu bekommen, dann wird ohne Absprache vergeben statt gar nicht.
pub(super) fn lock(places: &Places) -> Option<File> {
    fs::create_dir_all(&places.workers).ok()?;
    let file = File::options().create(true).truncate(false).write(true).open(places.lock()).ok()?;
    file.lock().ok().map(|()| file)
}

pub(super) fn choices(infos: &[AccountInfo]) -> Vec<Choice<'_>> {
    infos.iter().map(|a| Choice { id: &a.id, signed_in: a.signed_in, standing: a.standing }).collect()
}

impl Supervisor<'_> {
    /// Alle Arbeiter, die zählen: beendete und solche mit lebendem Aufseher.
    pub(super) fn peers(&self) -> Vec<WorkerRecord> {
        let mut all = all_records(self.world.places);
        all.retain(|r| r.phase.is_final() || r.supervisor.is_some_and(self.world.alive));
        all
    }

    /// Warten, bis der Arbeiter dran ist und ein Konto Luft hat; beides ist danach belegt.
    /// `None` = er läuft auf dem Server weiter.
    pub(super) fn choose(&mut self, pinned: &mut Option<String>) -> Result<Option<AccountInfo>, String> {
        let usable = |a: &AccountInfo| pinned.as_ref().is_none_or(|id| a.id == *id && a.signed_in);
        loop {
            if self.sit_still() {
                return Ok(None);
            }
            let now = self.now();
            let infos = self.world.ledger.accounts(now);
            if let Some(id) = pinned.as_ref().filter(|_| !infos.iter().any(usable)) {
                return Err(format!("Konto {id} unbekannt oder nicht angemeldet"));
            }
            let limits = self.world.ledger.limits();
            let held = lock(self.world.places);
            let all = self.peers();
            let secs = match gate(&self.rec, &all, &limits) {
                Gate::Go => {
                    let room = |id: &str| model_room(&infos, id, self.spec.model.as_deref());
                    let id = pinned.as_deref().or_else(|| account(&choices(&infos), None, &loads(&self.rec.name, &all), &limits, room));
                    if let Some(info) = id.and_then(|id| infos.iter().find(|a| a.id == id)) {
                        self.take(info);
                        let info = info.clone();
                        *pinned = None;
                        return Ok(Some(info));
                    }
                    let resets: Vec<f64> = infos.iter().flat_map(|a| a.resets.iter().copied()).collect();
                    let secs = wait_seconds(&resets, now);
                    self.rec.phase = Phase::Waiting;
                    self.rec.wait_until = Some(now + secs);
                    self.rec.queued_for = None;
                    self.save();
                    self.log("waiting", json!({"seconds": secs.round()}));
                    secs
                }
                Gate::Full => self.queue(None),
                Gate::Behind(name) | Gate::After(name) => self.queue(Some(name)),
            };
            drop(held);
            self.nap(secs);
        }
    }

    fn take(&mut self, info: &AccountInfo) {
        if self.rec.account != info.id {
            self.log("account", json!({"from": self.rec.account, "to": info.id}));
            self.rec.account = info.id.clone();
            (self.last_live, self.left) = (None, None);
        }
        self.rec.phase = Phase::Starting;
        (self.rec.wait_until, self.rec.queued_for) = (None, None);
        self.save();
    }

    fn queue(&mut self, behind: Option<String>) -> f64 {
        if self.rec.phase != Phase::Queued || self.rec.queued_for != behind {
            self.rec.phase = Phase::Queued;
            self.rec.wait_until = None;
            self.log("queued", json!({"for": behind}));
            self.rec.queued_for = behind;
            self.save();
        }
        QUEUE_POLL_S
    }
}
