//! Die echten Fassungen der Traits aus [`super::sys`].

use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::Duration;

use deck_core::account_choice::Standing;
use deck_core::accounts::{self, MAIN};
use deck_core::claude::usage::{self, UsageSnapshot};
use deck_core::claude::usage_live::{self, Live};
use deck_core::i18n::Lang;
use deck_core::isotime::parse_iso;
use deck_core::paths::{SETTINGS_FILE, load_json};
use deck_core::worker::args::CLEARED_ENV;
use deck_core::worker::limits::Limits;
use deck_core::worker::record::Proc;
use deck_win::junction;
use serde_json::{Map, Value};

use super::files::read_limits;
use super::places::{Places, remove_slot};
use super::sys::{AccountInfo, ClaudeProc, Clock, Launcher, Ledger, Line, Links};
use crate::guard;
use crate::usage::per_account;
use crate::usage::shared::{CACHE_FILE, default_dir};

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
        remove_slot(link)
    }
}

pub struct ClaudeLauncher {
    pub exe: PathBuf,
}

impl Launcher for ClaudeLauncher {
    fn spawn(&self, args: &[String], cwd: &Path, config_dir: &Path) -> io::Result<Box<dyn ClaudeProc>> {
        guard::check("claude starten")?;
        let mut cmd = Command::new(&self.exe);
        cmd.args(args).current_dir(cwd).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        for key in CLEARED_ENV {
            cmd.env_remove(key);
        }
        cmd.env("CLAUDE_CONFIG_DIR", config_dir).creation_flags(CREATE_NO_WINDOW);
        let mut child = cmd.spawn()?;
        let pid = child.id();
        let started = deck_win::procs::process_start(pid).unwrap_or(0);
        let lines = read_lines(child.stdout.take().ok_or_else(|| other("kein stdout"))?);
        if let Some(mut err) = child.stderr.take() {
            // Nur leeren, damit claude nicht an einem vollen Puffer hängt; der Text kann aus dem Verlauf stammen.
            std::thread::spawn(move || io::copy(&mut err, &mut io::sink()));
        }
        let stdin = child.stdin.take();
        Ok(Box::new(RealProc { child, stdin, lines, proc: Proc { pid, started } }))
    }
}

fn read_lines(out: impl Read + Send + 'static) -> Receiver<String> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(out).lines() {
            let Ok(line) = line else { break };
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    rx
}

struct RealProc {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<String>,
    proc: Proc,
}

impl ClaudeProc for RealProc {
    fn proc(&self) -> Proc {
        self.proc
    }

    fn send(&mut self, line: &str) -> io::Result<()> {
        let stdin = self.stdin.as_mut().ok_or_else(|| other("stdin ist zu"))?;
        stdin.write_all(line.as_bytes())?;
        stdin.write_all(b"\n")?;
        stdin.flush()
    }

    fn close_stdin(&mut self) {
        self.stdin = None;
    }

    fn next_line(&mut self, wait: Duration) -> Line {
        match self.lines.recv_timeout(wait) {
            Ok(l) => Line::Text(l),
            Err(RecvTimeoutError::Timeout) => Line::Idle,
            Err(RecvTimeoutError::Disconnected) => Line::Closed,
        }
    }

    fn wait_exit(&mut self) -> Option<i32> {
        self.stdin = None;
        self.child.wait().ok().and_then(|s| s.code())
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

    fn settings(&self) -> Map<String, Value> {
        load_json(&self.app_dir.join(SETTINGS_FILE)).and_then(|v| v.as_object().cloned()).unwrap_or_default()
    }

    fn state_dir(&self) -> PathBuf {
        self.app_dir.join("state")
    }

    fn snapshot(&self, id: &str, now: f64) -> Option<UsageSnapshot> {
        let file = if id == MAIN { self.usage_dir.join(CACHE_FILE) } else { per_account::cache_dir(&self.usage_dir, id).join(CACHE_FILE) };
        let cache = load_json(&file)?;
        let data = cache.get("data").filter(|d| d.is_object())?;
        let mut snap = UsageSnapshot::default();
        usage::apply(&mut snap, data, cache.get("data_ts").and_then(Value::as_f64), None, now, Lang::German);
        Some(snap)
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
                let snap = self.snapshot(&a.id, now);
                let live = usage_live::read(&self.state_dir(), &a.id);
                let mut resets: Vec<f64> = snap.iter().flat_map(|s| &s.limits).filter_map(|l| l.resets_at.as_deref().and_then(parse_iso)).collect();
                resets.extend(live.iter().flat_map(|l| [l.session, l.week]).flatten().filter_map(|w| w.resets_at));
                resets.extend(limits.week.get(&a.id).and_then(|l| l.until));
                let standing = limits.apply(&a.id, Standing::of(snap.as_ref(), live.as_ref(), now), now);
                AccountInfo { standing, models: deck_core::model_limit::ModelLimits::of(snap.as_ref(), &[], now), id: a.id, dir: a.dir, signed_in, resets }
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

pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> f64 {
        crate::fsutil::now_unix()
    }

    fn sleep(&self, secs: f64) {
        std::thread::sleep(Duration::from_secs_f64(secs.max(0.0)));
    }
}

const DETACHED_PROCESS: u32 = 0x0000_0008;
const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;

pub struct SystemProcs;

impl super::control::Procs for SystemProcs {
    fn alive(&self, p: Proc) -> bool {
        deck_win::procs::process_start(p.pid) == Some(p.started)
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
