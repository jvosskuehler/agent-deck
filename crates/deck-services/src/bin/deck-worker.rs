//! `deck-worker`: Arbeiter ohne Fenster starten, beobachten, umhängen, beenden.
//! Bedienung in `docs/BETRIEB.md`, Dateien in `docs/DATEIEN.md`, Rechnung in
//! `deck_core::worker`, Ablauf in `deck_workers`, Windows-Eigenes in `deck_services::worker::real`.

use std::process::ExitCode;

use deck_core::worker::record::Proc;
use deck_services::worker::cli::{Host, run};
use deck_services::worker::places::Places;
use deck_services::worker::real::{ClaudeLauncher, DiskLedger, DiskLinks, SystemProcs};
use deck_services::worker::sys::Launcher;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let places = Places::system();
    let ledger = DiskLedger::system(&places);
    let pid = std::process::id();
    let host = Host {
        places: &places,
        procs: &SystemProcs,
        links: &DiskLinks,
        ledger: &ledger,
        launcher: &|| deck_win::which::claude(&deck_core::paths::home_dir()).map(|exe| Box::new(ClaudeLauncher { exe }) as Box<dyn Launcher>),
        me: Proc { pid, started: deck_win::procs::process_start(pid).unwrap_or(0) },
        settings: ledger.settings(),
        foreign_limits: None,
    };
    ExitCode::from(u8::try_from(run(&args, &host)).unwrap_or(1))
}
