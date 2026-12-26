//! `deck-server worker …`: `deck-worker` auf dem Server (Ablauf: `deck_workers`, Bedienung:
//! `docs/BETRIEB.md`).
//!
//! Je Deck ein eigener Ordner `~/.local/share/agent-deck/workers/<Kennung>`: „a2“ heißt auf
//! jedem Laptop ein anderes Konto. Konten sind die des Laptops, angemeldet hier; Verbrauch
//! und Grenzen kommen von ihm (`budget.json`) und aus den Antworten auf dem Server.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::os::unix::fs::symlink;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use deck_core::account_files::CREDENTIALS;
use deck_core::claude::usage_live::{self, Live};
use deck_core::paths::{load_json, save_json};
use deck_core::remote::accounts::{AccountLogin, LoginState, Place, ServerAccount};
use deck_core::remote::proto::ServerWorker;
use deck_core::remote::slots::valid_name;
use deck_core::worker::limits::Limits;
use deck_core::worker::args::Spec;
use deck_core::worker::record::{Owner, Phase, Proc, WorkerRecord};
use deck_workers::cli::{self, Host};
use deck_workers::control::Procs;
use deck_workers::files::{anything_lost, read_limits, read_record, write_record};
use deck_workers::ledger::{self, Known};
use deck_workers::places::{HOME_ENV, Places};
use deck_workers::sys::{AccountInfo, ClaudeProc, Launcher, Ledger, Links};
use deck_workers::watch::WorkerWatch;
use deck_workers::child;
use serde_json::{Map, Value, json};

use super::session::load_spec;
use super::{Dirs, accounts, processes};

const NAME: &str = "workers";
const BUDGET: &str = "budget.json";
const LOGINS: &str = "logins.json";
const LIMITS_ELSEWHERE: &str = "Die Grenzen kommen vom Laptop: dort `deck-worker limit` aufrufen, sie gelten dann auch hier.";

pub fn root(dirs: &Dirs, deck: &str) -> PathBuf {
    dirs.base().join(NAME).join(deck)
}

pub fn places(dirs: &Dirs, deck: &str) -> Places {
    Places::under(&root(dirs, deck))
}

fn decks(dirs: &Dirs) -> Vec<String> {
    let all = fs::read_dir(dirs.base().join(NAME)).into_iter().flatten().flatten();
    all.map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| valid_name(n)).collect()
}

/// Startzeit samt Kennung dieses Hochfahrens: die Zeit allein zählt nach jedem Neustart
/// wieder von vorn, und mit ihr passte irgendwann ein fremder Prozess.
fn started(pid: u32) -> Option<u64> {
    let boot = fs::read_to_string("/proc/sys/kernel/random/boot_id").unwrap_or_default();
    let boot = boot.trim().bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3));
    processes::started(pid).map(|t| (boot & 0xff_ffff) << 40 | t & 0xff_ffff_ffff)
}

fn alive(p: Proc) -> bool {
    started(p.pid) == Some(p.started)
}

struct Symlinks;

impl Links for Symlinks {
    fn create(&self, link: &Path, target: &Path) -> io::Result<()> {
        link.parent().map_or(Ok(()), fs::create_dir_all)?;
        symlink(target, link)
    }

    /// Mit `rename` in einem Schritt: zwischendurch fände claude keinen Ordner und legte
    /// womöglich einen an. Der Zwischenname liegt neben `slots`, damit ihn kein Aufräumen trifft.
    fn retarget(&self, link: &Path, target: &Path) -> io::Result<()> {
        let (Some(name), Some(root)) = (link.file_name(), link.parent().and_then(Path::parent)) else { return Err(io::ErrorKind::InvalidInput.into()) };
        let new = root.join(format!(".slot-{}", name.to_string_lossy()));
        let _ = fs::remove_file(&new);
        symlink(target, &new)?;
        fs::rename(&new, link)
    }

    fn target(&self, link: &Path) -> Option<PathBuf> {
        fs::read_link(link).ok()
    }

    fn remove(&self, link: &Path) -> io::Result<bool> {
        if !fs::symlink_metadata(link).is_ok_and(|m| m.is_symlink()) {
            return Ok(false);
        }
        fs::remove_file(link).map(|()| true)
    }
}

struct ClaudeLauncher(PathBuf);

impl Launcher for ClaudeLauncher {
    fn spawn(&self, args: &[String], cwd: &Path, config_dir: &Path) -> io::Result<Box<dyn ClaudeProc>> {
        child::spawn(child::command(&self.0, args, cwd, config_dir), started)
    }
}

/// Der Aufseher erbt den PATH der Login-Shell, in der sein Chat läuft.
fn launcher(dirs: &Dirs) -> Option<Box<dyn Launcher>> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let exe = std::env::split_paths(&path).chain([dirs.home.join(".local/bin")]).map(|d| d.join("claude")).find(|p| p.is_file())?;
    Some(Box::new(ClaudeLauncher(exe)))
}

struct ServerProcs {
    home: PathBuf,
}

impl Procs for ServerProcs {
    fn alive(&self, p: Proc) -> bool {
        alive(p)
    }

    fn kill(&self, p: Proc) -> io::Result<()> {
        if !alive(p) || processes::end(&processes::family(&[p.pid]), Duration::ZERO) { Ok(()) } else { Err(io::Error::other(format!("Prozess {} endet nicht", p.pid))) }
    }

    /// In einer eigenen Sitzung (`setsid`): so überlebt er das Ende des Chats, von `tmux`
    /// und der ssh-Verbindung. Er steht im Home, sonst gälte der worktree für immer als benutzt.
    fn spawn_supervisor(&self, name: &str) -> io::Result<Proc> {
        let mut cmd = Command::new(std::env::current_exe()?);
        cmd.args(["worker", "supervise", name]).current_dir(&self.home).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        // SAFETY: `setsid` darf zwischen fork und exec aufgerufen werden und rührt keinen Speicher an.
        unsafe {
            cmd.pre_exec(|| if libc::setsid() == -1 { Err(io::Error::last_os_error()) } else { Ok(()) });
        }
        let pid = cmd.spawn()?.id();
        Ok(Proc { pid, started: started(pid).unwrap_or(0) })
    }
}

struct ServerLedger {
    dirs: Dirs,
    deck: String,
    places: Places,
}

impl ServerLedger {
    fn root(&self) -> PathBuf {
        root(&self.dirs, &self.deck)
    }

    /// Ist das Konto hier angemeldet? Was Claude zuletzt dazu sagte (`logins.json`, schreibt
    /// die Verbindung), gilt, bis sich die Anmeldedatei danach ändert.
    fn signed_in(&self, a: &ServerAccount, p: &Place, dir: &Path, now: f64) -> bool {
        let (file, noted) = (dir.join(CREDENTIALS), self.root().join(LOGINS));
        let at = |p: &Path| fs::metadata(p).ok().filter(|m| m.len() > 0).and_then(|m| m.modified().ok());
        let there = at(&file).is_some();
        let owner = accounts::owner_at(&self.dirs, p);
        let fits = there && (a.only || a.owner.is_none() || owner.is_none() || owner == a.owner);
        let logins: Vec<AccountLogin> = load_json(&noted).and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
        match logins.iter().find(|l| l.id == a.id) {
            Some(l) if l.state == LoginState::SignedIn => (there || *p == Place::Home) && l.until.is_none_or(|u| u > now),
            Some(l) if l.state == LoginState::NotHere => false,
            Some(_) => fits && at(&file) > at(&noted),
            None => fits,
        }
    }

    /// Der jüngste Stand: aus Antworten hiesiger Arbeiter und Chats oder vom Laptop.
    fn live(&self, id: &str, budget: &Value) -> Option<Live> {
        let laptop = budget.get("live").and_then(|l| l.get(id)).and_then(Live::parse);
        let named = |n: &String| load_spec(&self.dirs, n).is_some_and(|s| s.account.is_some());
        let chats = self.dirs.names(&self.deck).into_iter().filter(named).filter_map(|n| usage_live::read(&self.dirs.state(&n), id));
        chats.chain(usage_live::read(&self.root(), id)).chain(laptop).max_by(|a, b| a.ts.total_cmp(&b.ts))
    }
}

impl Ledger for ServerLedger {
    fn accounts(&self, now: f64) -> Vec<AccountInfo> {
        let budget = load_json(&self.root().join(BUDGET)).unwrap_or_default();
        let limits = self.limits();
        let one = |a: ServerAccount| {
            let p = accounts::place_of(&self.dirs, &a)?;
            let dir = accounts::config_dir(&self.dirs, &p).unwrap_or_else(|| self.dirs.home.join(".claude"));
            let signed_in = self.signed_in(&a, &p, &dir, now);
            let cache = budget.get("usage").and_then(|u| u.get(&a.id)).cloned();
            Some(ledger::info(Known { live: self.live(&a.id, &budget), id: a.id, dir, signed_in, cache }, &limits, now))
        };
        accounts::noted(&self.dirs, &self.deck).into_iter().filter_map(one).collect()
    }

    fn limits(&self) -> Limits {
        read_limits(&self.places, &Map::new())
    }

    fn write_live(&self, account: &str, live: Live) {
        let _ = usage_live::write(&self.root(), account, live);
    }
}

/// Der Ordner aus der Umgebung des Chats; in einer gewöhnlichen Shell der des einzigen Decks.
fn home_of(dirs: &Dirs) -> Option<PathBuf> {
    if let Some(own) = std::env::var_os(HOME_ENV).filter(|v| !v.is_empty()) {
        return Some(own.into());
    }
    match decks(dirs).as_slice() {
        [only] => Some(root(dirs, only)),
        _ => None,
    }
}

/// Zu welchem Laptop der Chat gehört, in dem dieser Befehl läuft.
pub fn deck(dirs: &Dirs) -> Option<String> {
    home_of(dirs)?.file_name().map(|n| n.to_string_lossy().into_owned())
}

pub fn main(dirs: &Dirs, args: &[String]) -> i32 {
    let Some(home) = home_of(dirs) else {
        eprintln!("WORKER_DECK_UNKNOWN: {HOME_ENV} fehlt; in einem Chat des Agent Decks ist sie gesetzt.");
        return 1;
    };
    let deck = home.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let places = Places::under(&home);
    let ledger = ServerLedger { dirs: dirs.clone(), deck, places: places.clone() };
    let pid = std::process::id();
    let host = Host {
        places: &places,
        procs: &ServerProcs { home: dirs.home.clone() },
        links: &Symlinks,
        ledger: &ledger,
        launcher: &|| launcher(dirs),
        me: Proc { pid, started: started(pid).unwrap_or(0) },
        settings: Map::new(),
        foreign_limits: Some(LIMITS_ELSEWHERE),
    };
    cli::run(args, &host)
}

/// Arbeiter fortsetzen, deren Aufseher ein Neustart des Servers beendet hat. In einer
/// Login-Shell, damit `claude` im PATH steht.
pub fn resume_lost(dirs: &Dirs) {
    let Ok(exe) = std::env::current_exe() else { return };
    for deck in decks(dirs).into_iter().filter(|d| anything_lost(&places(dirs, d), alive)) {
        let _ = Command::new("bash")
            .args(["-lic", concat!(deck_core::find_claude!(), r#"exec "$0" worker resume --lost"#)])
            .arg(&exe)
            .env(HOME_ENV, root(dirs, &deck))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

/// Läuft hier schon ein Arbeiter dieses Namens?
pub fn runs(dirs: &Dirs, name: &str) -> bool {
    decks(dirs).iter().filter_map(|d| read_record(&places(dirs, d), name)).any(|r| !r.phase.is_final() && r.supervisor.is_some_and(alive))
}

/// Arbeiter aufnehmen, die mit ihrem Chat vom Laptop kamen: wie verlorene, [`resume_lost`]
/// startet sie.
pub fn enlist(dirs: &Dirs, deck: &str, crew: Vec<Spec>, owner: &Owner) -> io::Result<()> {
    let places = places(dirs, deck);
    for spec in crew {
        let spec = Spec { owner: owner.clone(), ..spec };
        for old in [places.result(&spec.name), places.events(&spec.name)] {
            let _ = fs::remove_file(old);
        }
        save_json(&places.spec(&spec.name), &serde_json::to_value(&spec)?)?;
        let now = crate::env::unix_now();
        let rec = WorkerRecord { name: spec.name, cwd: spec.cwd, session_id: spec.resume, owner: spec.owner, phase: Phase::Failed, lost: true, started_at: now, updated_at: now, ..WorkerRecord::default() };
        write_record(&places, &rec)?;
    }
    Ok(())
}

/// Verbrauch und Grenzen vom Laptop übernehmen.
pub fn take_budget(dirs: &Dirs, deck: &str, usage: BTreeMap<String, Value>, live: BTreeMap<String, Value>, limits: &Value) -> io::Result<()> {
    save_json(&root(dirs, deck).join(BUDGET), &json!({"usage": usage, "live": live}))?;
    save_json(&places(dirs, deck).limits, limits)
}

pub fn note_logins(dirs: &Dirs, deck: &str, logins: &[AccountLogin]) -> io::Result<()> {
    save_json(&root(dirs, deck).join(LOGINS), &serde_json::to_value(logins)?)
}

pub fn watch(dirs: &Dirs, deck: &str) -> WorkerWatch {
    WorkerWatch::new(places(dirs, deck), alive)
}

/// Was das Deck davon für seine Kacheln braucht.
pub fn shown(watch: &mut WorkerWatch, now: f64) -> Vec<ServerWorker> {
    let mut all: Vec<ServerWorker> = watch.live(now).iter().map(|r| ServerWorker { name: r.name.clone(), phase: r.phase, owner: r.owner.clone() }).collect();
    all.sort_by(|a, b| a.name.cmp(&b.name));
    all
}

/// Konto-Ordner, auf die gerade ein Slot zeigt.
pub fn used_accounts(dirs: &Dirs) -> Vec<String> {
    let slots = decks(dirs).into_iter().flat_map(|d| fs::read_dir(places(dirs, &d).slots).into_iter().flatten().flatten());
    slots.filter_map(|e| Some(fs::read_link(e.path()).ok()?.file_name()?.to_string_lossy().into_owned())).collect()
}
