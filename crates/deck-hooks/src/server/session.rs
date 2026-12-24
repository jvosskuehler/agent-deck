//! Eine Sitzung auf dem Server: anlegen, anhängen, nach einem Neustart fortsetzen.

use std::fs;
use std::path::PathBuf;

use deck_core::field::text;
use deck_core::paths::{STANDBY_RULE_FILE, atomic_write, live_path, load_json, save_json, state_path, worktree_marker_path};
use deck_core::remote::launch::{EXIT_LOST, ServerSpec, resume_args, session_settings};
use deck_core::remote::slots::valid_name;
use serde_json::{Map, Value};

use super::tmux::Tmux;
use super::{Dirs, own_bin};

const SPEC: &str = "spec.json";
pub const SETTINGS: &str = "settings.json";
/// `claude` ist von selbst zu Ende: nach einem Neustart nicht wieder öffnen.
const ENDED: &str = "ended";
/// Aussehen der Deck-Agenten und das Theme dazu, vom Laptop mitgebracht.
const LOOK: &str = "agent.settings.json";
const THEME: &str = "theme.json";

pub fn load_spec(dirs: &Dirs, name: &str) -> Option<ServerSpec> {
    serde_json::from_value(load_json(&dirs.session(name).join(SPEC))?).ok()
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

/// Ordner und Dateien der Sitzung schreiben. Gab es sie schon (Server neu gestartet), geht
/// ihre letzte Session weiter statt einer neuen.
pub fn prepare(dirs: &Dirs, spec: &ServerSpec) -> Result<(), String> {
    let dir = dirs.session(&spec.name);
    let mut spec = spec.clone();
    if !spec.args.iter().any(|a| a == "--resume")
        && let Some(sid) = session_id(dirs, &spec.name, &spec.slot)
    {
        spec.args = resume_args(&spec.args, &sid);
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
    let theme = dirs.home.join(".claude").join("themes").join("papier.json");
    if !theme.exists()
        && let Ok(bytes) = fs::read(bin.join(THEME))
    {
        let _ = theme.parent().map(fs::create_dir_all);
        let _ = atomic_write(&theme, &bytes);
    }
    let _ = fs::remove_file(dir.join(ENDED));
    Ok(())
}

/// Sitzung starten, ohne sich anzuhängen. `bash -li` lädt den PATH des Nutzers.
pub fn start(dirs: &Dirs, tmux: &Tmux, name: &str) -> Result<(), String> {
    let exe: PathBuf = std::env::current_exe().map_err(|e| e.to_string())?;
    let argv = ["bash", "-lic", r#"exec "$0" run "$1""#, &exe.to_string_lossy(), name].map(String::from);
    if tmux.start(name, &argv) { Ok(()) } else { Err(format!("tmux konnte die Sitzung nicht starten ({})", dirs.session(name).display())) }
}

/// Was im Fenster des Laptops läuft. Rückgabe = Exit-Code: 0 = Fenster kann zu,
/// [`EXIT_LOST`] = die Sitzung verschwand ohne Zutun, das Fenster versucht es noch einmal.
pub fn attach(dirs: &Dirs, spec: &ServerSpec) -> i32 {
    if !valid_name(&spec.name) {
        eprintln!("Agent Deck: REMOTE_NAME_INVALID");
        return 1;
    }
    let tmux = Tmux::new(dirs);
    if !tmux.has(&spec.name)
        && let Err(e) = prepare(dirs, spec).and_then(|()| start(dirs, &tmux, &spec.name))
    {
        eprintln!("Agent Deck: REMOTE_START_FAILED: {e}");
        return EXIT_LOST;
    }
    let mut cmd = tmux.command();
    if std::env::var("TERM").is_ok_and(|t| t.is_empty() || t == "dumb" || t == "unknown") {
        cmd.env("TERM", "xterm-256color");
    }
    // `-d`: nach einem Netzausfall hängt oft noch die alte Verbindung an der Sitzung.
    let _ = cmd.args(["attach-session", "-d", "-t", &format!("={}", spec.name)]).status();
    if tmux.has(&spec.name) || ended(dirs, &spec.name) || !dirs.session(&spec.name).exists() { 0 } else { EXIT_LOST }
}
