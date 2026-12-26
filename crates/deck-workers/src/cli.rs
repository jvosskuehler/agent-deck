//! Die Befehlszeile von `deck-worker`, gleich auf jedem System. Bedienung in
//! `docs/BETRIEB.md`.

use deck_core::worker::args::{Command, LimitChange, PromptSource, Spec, USAGE, parse};
use deck_core::worker::record::{Owner, Proc};
use serde_json::{Map, Value, json};

use crate::child::SystemClock;
use crate::control::{Control, Procs, Reply, prompt_text};
use crate::files::log_event;
use crate::places::Places;
use crate::supervise::{World, supervise};
use crate::sys::{Clock, Launcher, Ledger, Links};

/// Was sich je System unterscheidet.
pub struct Host<'a> {
    pub places: &'a Places,
    pub procs: &'a dyn Procs,
    pub links: &'a dyn Links,
    pub ledger: &'a dyn Ledger,
    /// `None` = claude ist nicht zu finden.
    pub launcher: &'a dyn Fn() -> Option<Box<dyn Launcher>>,
    pub me: Proc,
    /// `deck_settings.json` (früherer Ort der Wochengrenzen).
    pub settings: Map<String, Value>,
    /// Warum sich die Grenzen hier nicht ändern lassen; `None` = sie gehören hierher.
    pub foreign_limits: Option<&'static str>,
}

fn read_prompt(p: &PromptSource) -> std::io::Result<String> {
    match p {
        PromptSource::File(f) => prompt_text(Some(f), None),
        PromptSource::Text(t) => prompt_text(None, Some(t)),
    }
}

fn reply(r: std::io::Result<String>) -> Reply {
    r.map_or_else(|e| (1, e.to_string()), |out| (0, out))
}

fn run_supervisor(host: &Host, name: &str) -> i32 {
    let missing = |what: &str| {
        log_event(host.places, name, SystemClock.now(), what, json!({}));
        1
    };
    let Some(spec) = deck_core::paths::load_json(&host.places.spec(name)).and_then(|v| serde_json::from_value(v).ok()) else { return missing("spec_missing") };
    let Some(launcher) = (host.launcher)() else { return missing("claude_missing") };
    let world = World { places: host.places, links: host.links, launcher: &*launcher, ledger: host.ledger, clock: &SystemClock, alive: &|p| host.procs.alive(p), kill: &|p| host.procs.kill(p) };
    supervise(&world, &spec, host.me).exit_code()
}

fn answer(host: &Host, cmd: Command) -> Reply {
    let control = Control { places: host.places, procs: host.procs, links: host.links, clock: &SystemClock };
    let owner = Owner::from_env(|k| std::env::var(k).ok());
    match cmd {
        Command::Supervise { name } => (run_supervisor(host, &name), String::new()),
        Command::Start { spec, prompt } => reply(read_prompt(&prompt).and_then(|text| control.start(Spec { owner, ..*spec }, text))),
        Command::Wait { name, timeout } => control.wait(&name, timeout),
        Command::Status { name, json } => control.status(&name, json),
        Command::List { json } => control.list(json),
        Command::Stop { name } => control.stop(&name),
        Command::Resume { name: Some(name) } => reply(control.resume(&name, &owner)),
        Command::Resume { name: None } => control.resume_lost(),
        Command::Limit(change) => match host.foreign_limits {
            Some(why) if change != LimitChange::default() => (1, why.into()),
            _ => control.limit(change, &host.settings),
        },
        Command::Switch { name, to } => control.switch(&name, to),
        Command::Send { name, prompt } => match read_prompt(&prompt) {
            Ok(text) => control.send(&name, &text),
            Err(e) => (1, e.to_string()),
        },
    }
}

/// Führt den Befehl aus, schreibt die Antwort und liefert den Exit-Code.
pub fn run(args: &[String], host: &Host) -> i32 {
    let (code, text) = match parse(args) {
        Ok(cmd) => answer(host, cmd),
        Err(e) => (64, format!("{e}\n\n{USAGE}")),
    };
    if !text.is_empty() {
        if code == 0 { println!("{text}") } else { eprintln!("{text}") }
    }
    code
}
