//! Stillhalten, solange der Chat eines Arbeiters auf den Server umzieht. Das Deck legt den
//! Auftrag ab ([`ask`]), der Aufseher beendet claude nach dem nächsten fertigen Schritt und
//! meldet `parked`. Danach geht es hier weiter ([`release`]) oder auf dem Server ([`gone`]).

use std::fs;
use std::io;

use deck_core::paths::{load_json, save_json};
use deck_core::worker::record::Phase;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::files::log_event;
use super::places::Places;
use super::supervise::Supervisor;

/// So oft sieht nach, wer gerade nichts tut.
const LOOK_S: f64 = 5.0;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Order {
    /// Ab dann auch mitten in einem Schritt.
    hard_at: f64,
    /// Danach gilt der Auftrag nicht mehr: das Deck gibt es wohl nicht mehr. Leer = er bleibt.
    until: Option<f64>,
    gone: bool,
}

fn write(places: &Places, name: &str, order: &Order) -> io::Result<()> {
    save_json(&places.park(name), &serde_json::to_value(order).map_err(io::Error::other)?)
}

pub fn ask(places: &Places, name: &str, hard_at: f64, until: Option<f64>) -> io::Result<()> {
    write(places, name, &Order { hard_at, until, gone: false })
}

pub fn gone(places: &Places, name: &str) -> io::Result<()> {
    write(places, name, &Order { gone: true, ..Order::default() })
}

pub fn release(places: &Places, name: &str) {
    let _ = fs::remove_file(places.park(name));
}

/// Wartet er nur noch darauf, dass der Server ihn übernimmt?
pub fn for_good(places: &Places, name: &str) -> bool {
    order(places, name, 0.0).is_some_and(|o| o.until.is_none())
}

fn order(places: &Places, name: &str, now: f64) -> Option<Order> {
    let o: Order = load_json(&places.park(name)).and_then(|v| serde_json::from_value(v).ok())?;
    o.until.is_none_or(|u| now < u).then_some(o)
}

impl Supervisor<'_> {
    fn order(&self) -> Option<Order> {
        order(self.world.places, &self.spec.name, self.now())
    }

    /// Soll claude jetzt enden? Ohne Sitzung gäbe es nichts fortzusetzen.
    pub(super) fn should_cut(&self) -> bool {
        self.progress.session_id.is_some() && self.order().is_some_and(|o| o.gone || self.progress.at_rest() || self.now() >= o.hard_at)
    }

    /// Kein claude läuft: warten, bis der Auftrag weg ist. `true` = der Server macht weiter.
    pub(super) fn sit_still(&mut self) -> bool {
        while let Some(o) = self.order() {
            if o.gone {
                return true;
            }
            if !self.rec.parked {
                self.rec.parked = true;
                (self.rec.phase, self.rec.wait_until, self.rec.queued_for) = (Phase::Waiting, None, None);
                self.save();
            }
            self.world.clock.sleep(1.0);
        }
        if std::mem::take(&mut self.rec.parked) {
            log_event(self.world.places, &self.spec.name, self.now(), "unpark", json!({}));
            self.save();
        }
        false
    }

    /// Schlafen, aber einen Auftrag zum Stillhalten bald bemerken.
    pub(super) fn nap(&self, secs: f64) {
        let mut left = secs;
        while left > 0.0 && self.order().is_none() {
            self.world.clock.sleep(left.min(LOOK_S));
            left -= LOOK_S;
        }
    }
}
