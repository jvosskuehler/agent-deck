//! Prozesse geschlossener Chats von selbst beenden: der Scan-Thread
//! (`deck_services::orphans`, Regeln in `deck_core::orphans`).
//!
//! Der Scan läuft nie im 400-ms-Takt der Oberfläche: ein eigener Thread schaut alle paar
//! Sekunden hin (`deck_services::orphans::scan_pause`) und SOFORT, wenn eine Agenten-Shell
//! endet (er wartet auf ihre Prozess-Handles). Dann tragen die Kinder noch die Eltern-PID
//! der eben gestorbenen Shell, und Kinder, die kurz vor dem Schließen gestartet sind,
//! werden noch zugeordnet.

use std::sync::Arc;
use std::time::Instant;

use deck_services::orphans::{Ended, OrphanWatch, scan_pause};

use crate::applog::note;

pub fn start(watch: Arc<OrphanWatch>) {
    let spawned = std::thread::Builder::new().name("orphans".into()).spawn(move || {
        loop {
            let started = Instant::now();
            let now = crate::now();
            watch.scan(now);
            for e in watch.end_abandoned(now) {
                note(describe(&e));
            }
            watch.wait(scan_pause(started.elapsed()));
        }
    });
    if let Err(e) = spawned {
        note(format!("orphans: Scan-Thread startet nicht: {e}"));
    }
}

fn describe(e: &Ended) -> String {
    let ports = if e.ports.is_empty() { String::new() } else { format!(", Ports {:?}", e.ports) };
    match &e.result {
        Ok(()) => format!("orphans: {} geschlossen, {} beendet (PIDs {:?}{ports})", e.slot, e.program, e.pids),
        Err(why) => format!("orphans: {} geschlossen, {} nicht ganz beendet, kein neuer Versuch: {why}", e.slot, e.program),
    }
}
