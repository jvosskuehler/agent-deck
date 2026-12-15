//! Selbst-Update in einem eigenen Thread: Laden dauert, und der Takt des Decks soll nicht
//! warten (`deck_services::updater`).

use std::sync::Arc;
use std::time::Duration;

use deck_services::updater::{UpdateEvent, Updater};

use crate::applog::note;

/// So oft fragt der Thread, ob etwas fällig ist; nach GitHub sieht er nur alle paar Stunden.
const TICK: Duration = Duration::from_secs(60);

pub fn start(updater: Arc<Updater>) {
    if let Some(e) = updater.settle(crate::now()) {
        note(describe(&e));
    }
    let spawned = std::thread::Builder::new().name("updater".into()).spawn(move || {
        loop {
            std::thread::sleep(TICK);
            for e in updater.tick(crate::now()) {
                note(describe(&e));
            }
        }
    });
    if let Err(e) = spawned {
        note(format!("Selbst-Update: Thread startet nicht: {e}"));
    }
}

fn describe(e: &UpdateEvent) -> String {
    match e {
        UpdateEvent::Installed { tag } => format!("Selbst-Update: {tag} installiert"),
        UpdateEvent::NotInstalled { tag, tries } => {
            format!("Selbst-Update: {tag} nach {tries} Versuch(en) nicht installiert, Protokoll update.log")
        }
        UpdateEvent::UpToDate { tag } => format!("Selbst-Update: aktuell ({tag})"),
        UpdateEvent::Downloaded { tag } => format!("Selbst-Update: {tag} geladen, installiert, sobald kein Agent arbeitet"),
        UpdateEvent::Installing { tag } => format!("Selbst-Update: Installer für {tag} gestartet, das Deck startet gleich neu"),
        UpdateEvent::GaveUp { tag } => format!("Selbst-Update: {tag} aufgegeben, bitte install.ps1 von Hand ausführen"),
        UpdateEvent::Failed { step, why } => format!("Selbst-Update: {step} gescheitert ({why})"),
    }
}
