//! Die Windows-Fassungen der Traits aus `deck_workers::sys`.

use std::io;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use deck_core::accounts::{self, MAIN};
use deck_core::claude::usage_live::{self, Live};
use deck_core::i18n::Lang;
use deck_core::paths::{SETTINGS_FILE, load_json};
use deck_core::worker::limits::Limits;
use deck_core::worker::record::Proc;
use deck_win::junction::{self, Entry};
use deck_workers::child;
use deck_workers::ledger::{self, Known};
use serde_json::{Map, Value};

use super::files::read_limits;
use super::places::Places;
use super::sys::{AccountInfo, ClaudeProc, Launcher, Ledger, Links};
use crate::guard;
use crate::usage::per_account::usage_cache;
use crate::usage::shared::default_dir;

pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn other(e: impl ToString) -> io::Error {
    io::Error::other(e.to_string())
}

pub struct DiskLinks;

impl Links for DiskLinks {
    fn create(&self, link: &Path, target: &Path) -> io::Result<()> {
        guard::check("Slot-Junction anlegen")?;
        if let Some(parent) = link.parent() {
            std::fs::create_dir_all(parent)?;
        }
        junction::create(link, target).map_err(other)
    }

    fn retarget(&self, link: &Path, target: &Path) -> io::Result<()> {
        guard::check("Slot-Junction umhängen")?;
        junction::retarget(link, target).map_err(other)
    }

    fn target(&self, link: &Path) -> Option<PathBuf> {
        junction::target(link)
    }

    fn remove(&self, link: &Path) -> io::Result<bool> {
        guard::check("Slot-Junction entfernen")?;
        // Nur `remove_dir` auf die Verknüpfung selbst, nie rekursiv.
        match junction::entry(link) {
            Entry::DirLink => std::fs::remove_dir(link).map(|()| true),
            _ => Ok(false),
        }
    }
}

pub struct ClaudeLauncher {
    pub exe: PathBuf,
}

impl Launcher for ClaudeLauncher {
    fn spawn(&self, args: &[String], cwd: &Path, config_dir: &Path) -> io::Result<Box<dyn ClaudeProc>> {
        guard::check("claude starten")?;
        let mut cmd = child::command(&self.exe, args, cwd, config_dir);
        cmd.creation_flags(CREATE_NO_WINDOW);
        child::spawn(cmd, deck_win::procs::process_start)
    }
}

/// Konten aus `deck_settings.json`, Anmeldestand wie das Deck ihn prüft, Auslastung aus
/// dem Poller-Cache (nur gelesen) und aus `state\usage-live`.
pub struct DiskLedger {
    pub app_dir: PathBuf,
    pub claude_dir: PathBuf,
    pub home: PathBuf,
    pub usage_dir: PathBuf,
    pub places: Places,
}

impl DiskLedger {
    pub fn system(places: &Places) -> DiskLedger {
        let home = deck_core::paths::home_dir();
        let inherited = std::env::var_os("CLAUDE_CONFIG_DIR").filter(|d| !places.holds(Path::new(d)));
        let app_dir = deck_core::paths::app_dir();
        let inherited = inherited.filter(|d| !accounts::is_account_dir(Path::new(d), &app_dir));
        DiskLedger { claude_dir: deck_core::paths::claude_dir_in(inherited.as_deref(), &home), app_dir, home, usage_dir: default_dir(), places: places.clone() }
    }

    pub fn settings(&self) -> Map<String, Value> {
        load_json(&self.app_dir.join(SETTINGS_FILE)).and_then(|v| v.as_object().cloned()).unwrap_or_default()
    }

    fn state_dir(&self) -> PathBuf {
        self.app_dir.join("state")
    }

    /// Der Cache des Pollers für dieses Konto.
    fn cache(&self, id: &str) -> Option<Value> {
        load_json(&usage_cache(&self.usage_dir, id))
    }
}

impl Ledger for DiskLedger {
    fn accounts(&self, now: f64) -> Vec<AccountInfo> {
        let settings = self.settings();
        let limits = read_limits(&self.places, &settings);
        accounts::list(&settings, &self.claude_dir, Lang::German)
            .into_iter()
            .map(|a| {
                let claude_json = if a.id == MAIN { self.home.join(".claude.json") } else { a.dir.join(".claude.json") };
                // Wie im Deck: das Hauptkonto zählt immer als angemeldet (API-Schlüssel ohne `.credentials.json`).
                let signed_in = a.id == MAIN || crate::account_dirs::sign_in_at(&a.dir.join(".credentials.json"), &claude_json).signed_in;
                let (cache, live) = (self.cache(&a.id), usage_live::read(&self.state_dir(), &a.id));
                ledger::info(Known { id: a.id, dir: a.dir, signed_in, cache, live }, &limits, now)
            })
            .collect()
    }

    fn limits(&self) -> Limits {
        read_limits(&self.places, &self.settings())
    }

    fn write_live(&self, account: &str, live: Live) {
        let _ = usage_live::write(&self.state_dir(), account, live);
    }
}

const DETACHED_PROCESS: u32 = 0x0000_0008;
const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;

pub struct SystemProcs;

/// Lebt genau dieser Prozess noch (PID und Startzeit)?
pub fn alive(p: Proc) -> bool {
    deck_win::procs::process_start(p.pid) == Some(p.started)
}

impl super::control::Procs for SystemProcs {
    fn alive(&self, p: Proc) -> bool {
        alive(p)
    }

    fn kill(&self, p: Proc) -> io::Result<()> {
        if !self.alive(p) {
            return Ok(());
        }
        deck_win::procs::kill_tree(p.pid).map_err(other)
    }

    /// Losgelöst: eigene Prozessgruppe, keine Konsole, nach Möglichkeit außerhalb des
    /// Job-Objekts des Aufrufers. `start` endet sofort danach; damit hat der Aufseher
    /// keine lebende Elternkette, und `taskkill /T` auf den Aufrufer erreicht ihn nicht.
    fn spawn_supervisor(&self, name: &str) -> io::Result<Proc> {
        guard::check("Aufseher starten")?;
        let exe = std::env::current_exe()?;
        let base = DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP;
        let mut last = None;
        for flags in [base | CREATE_BREAKAWAY_FROM_JOB, base] {
            let mut cmd = Command::new(&exe);
            cmd.args(["supervise", name]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).creation_flags(flags);
            match cmd.spawn() {
                Ok(child) => {
                    let pid = child.id();
                    return Ok(Proc { pid, started: deck_win::procs::process_start(pid).unwrap_or(0) });
                }
                Err(e) => last = Some(e),
            }
        }
        Err(last.unwrap_or_else(|| other("Aufseher startet nicht")))
    }
}
