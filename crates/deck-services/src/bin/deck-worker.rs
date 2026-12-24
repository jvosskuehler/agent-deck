//! `deck-worker`: Arbeiter ohne Fenster starten, beobachten, umhängen, beenden.
//! Bedienung in `docs/BETRIEB.md`, Dateien in `docs/DATEIEN.md`, Rechnung in
//! `deck_core::worker`, Wirkung in `deck_services::worker`.

use std::process::ExitCode;

use deck_core::worker::args::{Command, PromptSource, Spec, USAGE, parse};
use deck_core::worker::record::{Owner, Proc};
use deck_services::worker::control::{Control, Procs, prompt_text};
use deck_services::worker::files::log_event;
use deck_services::worker::places::Places;
use deck_services::worker::real::{ClaudeLauncher, DiskLedger, DiskLinks, SystemClock, SystemProcs};
use deck_services::worker::supervise::{World, supervise};

fn finish((code, text): (i32, String)) -> ExitCode {
    if !text.is_empty() {
        if code == 0 { println!("{text}") } else { eprintln!("{text}") }
    }
    ExitCode::from(u8::try_from(code).unwrap_or(1))
}

fn read_prompt(p: &PromptSource) -> std::io::Result<String> {
    match p {
        PromptSource::File(f) => prompt_text(Some(f), None),
        PromptSource::Text(t) => prompt_text(None, Some(t)),
    }
}

fn run_supervisor(places: &Places, name: &str) -> ExitCode {
    let spec = deck_core::paths::load_json(&places.spec(name)).and_then(|v| serde_json::from_value(v).ok());
    let Some(spec) = spec else {
        log_event(places, name, deck_services::fsutil::now_unix(), "spec_missing", serde_json::json!({}));
        return ExitCode::from(1);
    };
    let Some(exe) = deck_win::which::claude(&deck_core::paths::home_dir()) else {
        log_event(places, name, deck_services::fsutil::now_unix(), "claude_missing", serde_json::json!({}));
        return ExitCode::from(1);
    };
    let pid = std::process::id();
    let me = Proc { pid, started: deck_win::procs::process_start(pid).unwrap_or(0) };
    let ledger = DiskLedger::system(places);
    let world = World { places, links: &DiskLinks, launcher: &ClaudeLauncher { exe }, ledger: &ledger, clock: &SystemClock, alive: &|p| SystemProcs.alive(p) };
    ExitCode::from(u8::try_from(supervise(&world, &spec, me).exit_code()).unwrap_or(1))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = match parse(&args) {
        Ok(c) => c,
        Err(e) => return finish((64, format!("{e}\n\n{USAGE}"))),
    };
    let places = Places::system();
    let control = Control { places: &places, procs: &SystemProcs, links: &DiskLinks, clock: &SystemClock };
    let owner = Owner::from_env(|k| std::env::var(k).ok());
    match cmd {
        Command::Supervise { name } => run_supervisor(&places, &name),
        Command::Start { spec, prompt } => finish(match read_prompt(&prompt).and_then(|text| control.start(Spec { owner, ..*spec }, text)) {
            Ok(out) => (0, out),
            Err(e) => (1, e.to_string()),
        }),
        Command::Wait { name, timeout } => finish(control.wait(&name, timeout)),
        Command::Status { name, json } => finish(control.status(&name, json)),
        Command::List { json } => finish(control.list(json)),
        Command::Stop { name } => finish(control.stop(&name)),
        Command::Resume { name: Some(name) } => finish(match control.resume(&name, &owner) {
            Ok(out) => (0, out),
            Err(e) => (1, e.to_string()),
        }),
        Command::Resume { name: None } => finish(control.resume_lost()),
        Command::Limit(change) => {
            let settings = deck_core::paths::load_json(&deck_core::paths::app_dir().join(deck_core::paths::SETTINGS_FILE));
            finish(control.limit(change, &settings.and_then(|v| v.as_object().cloned()).unwrap_or_default()))
        }
        Command::Switch { name, to } => finish(control.switch(&name, to)),
        Command::Send { name, prompt } => finish(match read_prompt(&prompt) {
            Ok(text) => control.send(&name, &text),
            Err(e) => (1, e.to_string()),
        }),
    }
}
