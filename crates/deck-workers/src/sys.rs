//! Was der Aufseher nach außen tut, hinter Traits: Junctions, claude starten, Konten und
//! Auslastung lesen, Zeit. Die echten Fassungen stehen je
//! System woanders (`lib.rs`), Tests nehmen Attrappen.

use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use deck_core::account_choice::Standing;
use deck_core::model_limit::ModelLimits;
use deck_core::claude::usage_live::Live;
use deck_core::worker::limits::Limits;
use deck_core::worker::record::Proc;

pub trait Links {
    fn create(&self, link: &Path, target: &Path) -> io::Result<()>;
    fn retarget(&self, link: &Path, target: &Path) -> io::Result<()>;
    fn target(&self, link: &Path) -> Option<PathBuf>;
    /// Nur die Verknüpfung entfernen, nie ihr Ziel; `false` = dort lag keine.
    fn remove(&self, link: &Path) -> io::Result<bool>;
}

/// Eine Zeile von claudes stdout, oder warum keine kam.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Line {
    Text(String),
    Idle,
    /// stdout ist zu: der Prozess endet oder ist schon weg.
    Closed,
}

pub trait ClaudeProc {
    fn proc(&self) -> Proc;
    fn send(&mut self, line: &str) -> io::Result<()>;
    fn close_stdin(&mut self);
    fn next_line(&mut self, wait: Duration) -> Line;
    /// Auf das Ende warten; `None` = Exit-Code unbekannt.
    fn wait_exit(&mut self) -> Option<i32>;
    /// Warum claude endete, als fester Begriff aus seiner Fehlerausgabe, nie ihr Text.
    fn exit_reason(&self) -> Option<&'static str> {
        None
    }
}

pub trait Launcher {
    fn spawn(&self, args: &[String], cwd: &Path, config_dir: &Path) -> io::Result<Box<dyn ClaudeProc>>;
}

/// Ein Konto aus Sicht des Aufsehers.
#[derive(Debug, Clone, PartialEq)]
pub struct AccountInfo {
    pub id: String,
    pub dir: PathBuf,
    pub signed_in: bool,
    /// Mit der Wochengrenze für Arbeiter verrechnet (`Limits::apply`).
    pub standing: Standing,
    /// Wochenlimits einzelner Modelle (`deck_core::model_limit`).
    pub models: ModelLimits,
    /// Alle bekannten Resets (5 Stunden, Woche, Ablauf einer eigenen Grenze), Unix-Sekunden.
    pub resets: Vec<f64>,
}

pub trait Ledger {
    fn accounts(&self, now: f64) -> Vec<AccountInfo>;
    fn limits(&self) -> Limits;
    fn write_live(&self, account: &str, live: Live);
}

pub trait Clock {
    fn now(&self) -> f64;
    fn sleep(&self, secs: f64);
}
