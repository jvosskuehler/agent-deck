//! Eine Sitzung auf dem Server: anlegen, anhängen, nach einem Neustart fortsetzen.

use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use deck_core::claude::session_copy::copy_beside;
use deck_core::claude::usage_live;
use deck_core::field::text;
use deck_core::paths::{STANDBY_RULE_FILE, atomic_write, live_path, load_json, save_json, state_path, worktree_marker_path};
use deck_core::remote::accounts::ServerAccount;
use deck_core::remote::launch::{EXIT_LOST, ServerSpec, resume_args, session_settings};
use deck_core::remote::moving::NOTE;
use deck_core::remote::slots::valid_name;
use deck_core::slot_state;
use deck_core::worker::record::Owner;
use serde_json::{Map, Value};

use crate::env::unix_now;

use super::processes::{self, Process};
use super::tmux::Tmux;
use super::{Dirs, accounts, moving, own_bin, relay, workers};

const SPEC: &str = "spec.json";
pub const SETTINGS: &str = "settings.json";
/// `claude` ist von selbst zu Ende: nach einem Neustart nicht wieder öffnen.
const ENDED: &str = "ended";
/// Sie verschwand, während der Server weiterlief: nach dem nächsten Hochfahren nicht von selbst
/// öffnen. Ihr Fenster holt sie weiterhin zurück.
const GONE: &str = "gone";
/// Was vor einem verlangten Neustart noch lief. Liegt da, bis alles davon zu Ende ist: ein
/// Versuch kann mittendrin abreißen.
const STOPPING: &str = "stopping.json";
/// So lange darf `claude` sich noch ordentlich beenden.
const STOP: Duration = Duration::from_secs(5);
/// Aussehen der Deck-Agenten und das Theme dazu, vom Laptop mitgebracht.
const LOOK: &str = "agent.settings.json";
const THEME: &str = "theme.json";

pub fn load_spec(dirs: &Dirs, name: &str) -> Option<ServerSpec> {
    serde_json::from_value(load_json(&dirs.session(name).join(SPEC))?).ok()
}

/// Kennung des Decks aus einem Sitzungsnamen (`slots::fresh_name`).
pub fn deck_of(name: &str) -> &str {
    name.split('-').next().unwrap_or(name)
}

/// Die Session, die in dieser Sitzung zuletzt lief (aus den Hooks).
pub fn session_id(dirs: &Dirs, name: &str, slot: &str) -> Option<String> {
    let st = load_json(&state_path(&dirs.state(name), slot))?;
    text(st.get("session_id")).filter(|s| deck_core::agent_flags::valid_session(s)).map(String::from)
}

/// Ordner, in denen der Agent dieser Sitzung arbeitet: Start, Hooks, Statuszeile, Ticket.
pub fn places(dirs: &Dirs, name: &str) -> Vec<String> {
    let Some(spec) = load_spec(dirs, name) else { return Vec::new() };
    let state = dirs.state(name);
    let cwd = |p: PathBuf| text(load_json(&p)?.get("cwd")).map(String::from);
    let marker = fs::read_to_string(worktree_marker_path(&state, &spec.slot)).ok().map(|t| t.trim().to_string());
    [cwd(state_path(&state, &spec.slot)), cwd(live_path(&state, &spec.slot)), marker, Some(spec.cwd)].into_iter().flatten().filter(|p| !p.is_empty()).collect()
}

pub fn ended(dirs: &Dirs, name: &str) -> bool {
    dirs.session(name).join(ENDED).exists()
}

pub fn mark_ended(dirs: &Dirs, name: &str) {
    let _ = fs::write(dirs.session(name).join(ENDED), "");
}

pub fn gone(dirs: &Dirs, name: &str) -> bool {
    dirs.session(name).join(GONE).exists()
}

pub fn mark_gone(dirs: &Dirs, name: &str) {
    let _ = fs::write(dirs.session(name).join(GONE), "");
}

/// Das Transcript einer Session, unter `~/.claude/projects/<Ordner>`.
fn transcript(dirs: &Dirs, sid: &str) -> Option<PathBuf> {
    let all = fs::read_dir(dirs.home.join(".claude").join("projects")).ok()?;
    all.flatten().map(|e| e.path().join(format!("{sid}.jsonl"))).find(|p| p.is_file())
}

/// Lief `claude` schon nach diesen Angaben? Dann ist die Zustandsdatei jünger als sie.
fn has_run(dirs: &Dirs, name: &str, slot: &str) -> bool {
    let at = |p: PathBuf| fs::metadata(p).ok()?.modified().ok();
    at(state_path(&dirs.state(name), slot)).zip(at(dirs.session(name).join(SPEC))).is_some_and(|(state, spec)| state > spec)
}

fn resumed(args: &[String]) -> Option<&String> {
    args.iter().position(|a| a == "--resume").and_then(|i| args.get(i + 1))
}

/// Womit `claude` startet. Die Session geht dort weiter, wo sie auf dem Server steht: das
/// Deck kann einen älteren Stand haben (Netz weg, Neustart). Der Auftrag am Ende der
/// Argumente läuft nur einmal.
fn continued_args(dirs: &Dirs, spec: &ServerSpec, before: Option<&ServerSpec>) -> Vec<String> {
    let same_start = before.is_some_and(|b| spec.renew <= b.renew);
    // Bis zur ersten Frage gibt es eine Id, aber noch nichts, womit `--resume` weiterginge.
    let sid = session_id(dirs, &spec.name, &spec.slot).filter(|s| transcript(dirs, s).is_some());
    let args = match before {
        // Das Fenster nennt womöglich noch das Gespräch, von dem hier längst eine Kopie weitergeht.
        Some(b) if same_start && (spec.renew > 0 || sid.is_some() && resumed(&b.args) == sid.as_ref()) => &b.args,
        _ => &spec.args,
    };
    let Some(sid) = sid else { return args.clone() };
    match resumed(args) {
        None => resume_args(args, &sid),
        Some(_) if same_start && has_run(dirs, &spec.name, &spec.slot) => resume_args(args, &sid),
        Some(_) if !same_start && spec.renew > 0 => args.iter().map(|a| if Some(a) == resumed(args) { sid.clone() } else { a.clone() }).collect(),
        Some(_) => args.clone(),
    }
}

/// Gehört die Session einem anderen Konto derselben Organisation, geht eine Kopie weiter
/// (`deck_core::claude::session_copy`). Scheitert das, fragt `claude` selbst nach.
fn own_session(dirs: &Dirs, account: &ServerAccount, args: &mut [String]) {
    let Some(sid) = resumed(args).cloned() else { return };
    let (Some(place), Some(log)) = (accounts::place_of(dirs, account), transcript(dirs, &sid)) else { return };
    let Ok(new) = fs::read_to_string("/proc/sys/kernel/random/uuid") else { return };
    match copy_beside(&log, &sid, &accounts::claude_json(dirs, &place), new.trim().to_string()) {
        Ok(Some(copy)) => args.iter_mut().filter(|a| **a == sid).for_each(|a| a.clone_from(&copy.session_id)),
        Ok(None) => {}
        Err(e) => eprintln!("REMOTE_SESSION_COPY_FAILED: {e}"),
    }
}

/// Der alte Stand („denkt“) bliebe sonst stehen, bis jemand wieder etwas fragt. Vor den
/// Startangaben, damit die Datei älter bleibt als sie ([`has_run`]).
fn report_resumed(dirs: &Dirs, spec: &ServerSpec, sid: &str) {
    let file = state_path(&dirs.state(&spec.name), &spec.slot);
    let Some(Value::Object(old)) = load_json(&file) else { return };
    let mut st = old.clone();
    slot_state::resumed(&mut st, Some(sid), unix_now());
    if st != old {
        let _ = save_json(&file, &Value::Object(st));
    }
}

/// Ordner und Dateien der Sitzung schreiben. Gab es sie schon (Server neu gestartet,
/// Kontowechsel), geht ihre letzte Session weiter statt einer neuen.
pub fn prepare(dirs: &Dirs, spec: &ServerSpec) -> Result<(), String> {
    let dir = dirs.session(&spec.name);
    let before = load_spec(dirs, &spec.name);
    let mut spec = spec.clone();
    spec.args = continued_args(dirs, &spec, before.as_ref());
    if let Some(b) = &before {
        spec.renew = spec.renew.max(b.renew);
        // Ohne Kontoangabe steht dort alles unter `main`, auch der Verbrauch anderer Konten.
        if b.account.is_none() && spec.account.is_some() {
            let _ = fs::remove_dir_all(dirs.state(&spec.name).join(usage_live::DIR_NAME));
        }
    }
    // Ein Deck, das gerade erst startet, kennt das Konto noch nicht; ein älteres nie.
    spec.account = spec.account.or_else(|| before.as_ref().and_then(|b| b.account.clone()));
    // Vor der Kopie für ein anderes Konto: der Hinweis liegt unter der Id vom Laptop.
    let from_laptop = resumed(&spec.args).cloned();
    let moved = from_laptop.as_ref().and_then(|sid| moving::note_of(dirs, sid));
    if let Some(a) = &mut spec.account {
        *a = accounts::known(dirs, deck_of(&spec.name), a);
        accounts::ensure(dirs, a).map_err(|e| format!("REMOTE_ACCOUNT_DIR_FAILED: {e}"))?;
        own_session(dirs, a, &mut spec.args);
    }
    if before.is_some() && let Some(sid) = resumed(&spec.args) {
        report_resumed(dirs, &spec, sid);
    }
    let io = |e: std::io::Error| format!("{}: {e}", dir.display());
    fs::create_dir_all(dirs.state(&spec.name)).map_err(io)?;
    let bin = own_bin().ok_or("Programmordner unbekannt")?;
    let look = match load_json(&bin.join(LOOK)) {
        Some(Value::Object(m)) => m,
        _ => Map::new(),
    };
    let settings = session_settings(look, &spec.settings, &bin.to_string_lossy());
    save_json(&dir.join(SETTINGS), &Value::Object(settings)).map_err(io)?;
    save_json(&dir.join(SPEC), &serde_json::to_value(&spec).map_err(|e| e.to_string())?).map_err(io)?;
    if spec.rule {
        fs::write(dir.join(STANDBY_RULE_FILE), "").map_err(io)?;
    }
    if let Some(note) = moved {
        fs::write(dir.join(NOTE), note).map_err(io)?;
    }
    let theme = dirs.home.join(".claude").join("themes").join("papier.json");
    if !theme.exists()
        && let Ok(bytes) = fs::read(bin.join(THEME))
    {
        let _ = theme.parent().map(fs::create_dir_all);
        let _ = atomic_write(&theme, &bytes);
    }
    for mark in [ENDED, GONE] {
        let _ = fs::remove_file(dir.join(mark));
    }
    if let Some(sid) = from_laptop {
        let owner = Owner { session: resumed(&spec.args).cloned(), shell: Some(spec.name.clone()) };
        workers::enlist(dirs, deck_of(&spec.name), moving::take_crew(dirs, &sid), &owner).map_err(io)?;
    }
    Ok(())
}

/// Sitzung starten, ohne sich anzuhängen. `bash -li` lädt den PATH des Nutzers.
pub fn start(dirs: &Dirs, tmux: &Tmux, name: &str) -> Result<(), String> {
    let exe: PathBuf = std::env::current_exe().map_err(|e| e.to_string())?;
    let argv = ["bash", "-lic", concat!(deck_core::find_claude!(), r#"exec "$0" run "$1""#), &exe.to_string_lossy(), name].map(String::from);
    if tmux.start(name, &argv) { Ok(()) } else { Err(format!("tmux konnte die Sitzung nicht starten ({})", dirs.session(name).display())) }
}

/// Startet die Sitzung nach neuen Angaben neu, wenn das Deck es verlangt ([`ServerSpec::renew`])
/// und es noch nicht geschehen ist. Die alte muss vorher ganz zu Ende sein.
fn renew(dirs: &Dirs, tmux: &Tmux, spec: &ServerSpec) -> Result<(), String> {
    let file = dirs.session(&spec.name).join(STOPPING);
    let wanted = spec.renew > load_spec(dirs, &spec.name).map_or(0, |s| s.renew);
    if wanted && tmux.has(&spec.name) {
        let all = serde_json::to_value(tmux.family(&spec.name)).map_err(|e| e.to_string())?;
        save_json(&file, &all).map_err(|e| format!("REMOTE_STOP_FAILED: {e}"))?;
        tmux.kill(&spec.name);
    }
    let Some(left) = load_json(&file).and_then(|v| serde_json::from_value::<Vec<Process>>(v).ok()) else { return Ok(()) };
    if !processes::end(&left, STOP) || wanted && tmux.has(&spec.name) {
        return Err("REMOTE_STOP_FAILED".into());
    }
    let _ = fs::remove_file(&file);
    Ok(())
}

/// Eine Sperre je Sitzung: ein abgerissener Versuch läuft auf dem Server oft noch, wenn der
/// nächste schon da ist.
fn locked<T>(dirs: &Dirs, name: &str, f: impl FnOnce() -> T) -> T {
    let dir = dirs.base().join("locks");
    let file = fs::create_dir_all(&dir).and_then(|()| fs::File::create(dir.join(name)));
    if let Ok(f) = &file {
        let _ = f.lock();
    }
    f()
}

/// Was im Fenster des Laptops läuft. Rückgabe = Exit-Code: 0 = Fenster kann zu,
/// [`EXIT_LOST`] = die Sitzung verschwand ohne Zutun, das Fenster versucht es noch einmal.
pub fn attach(dirs: &Dirs, spec: &ServerSpec) -> i32 {
    if !valid_name(&spec.name) {
        eprintln!("Agent Deck: REMOTE_NAME_INVALID");
        return 1;
    }
    let tmux = Tmux::new(dirs);
    let up = locked(dirs, &spec.name, || {
        renew(dirs, &tmux, spec)?;
        if tmux.has(&spec.name) { Ok(()) } else { prepare(dirs, spec).and_then(|()| start(dirs, &tmux, &spec.name)) }
    });
    if let Err(e) = up {
        eprintln!("Agent Deck: REMOTE_START_FAILED: {e}");
        return EXIT_LOST;
    }
    let mut cmd = tmux.command();
    if std::env::var("TERM").is_ok_and(|t| t.is_empty() || t == "dumb" || t == "unknown") {
        cmd.env("TERM", "xterm-256color");
    }
    // `-d`: nach einem Netzausfall hängt oft noch die alte Verbindung an der Sitzung.
    cmd.args(["attach-session", "-d", "-t", &format!("={}", spec.name)]);
    let _ = relay::run(cmd);
    if tmux.has(&spec.name) || ended(dirs, &spec.name) || !dirs.session(&spec.name).exists() { 0 } else { EXIT_LOST }
}
