//! `deck-server run <name>`: läuft in der `tmux`-Sitzung und startet dort `claude`, wie
//! `wt_agent.ps1` im Windows-Fenster. Danach bleibt eine Shell stehen.

use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use deck_core::accounts::{ENV_ID, ENV_LABEL};
use deck_core::orphans::MARKER_VAR;
use deck_core::remote::launch::ServerSpec;
use deck_core::worker::LINE_MOD;
use deck_core::wsl::{ENV_CLAUDE_DIR, ENV_STATE};
use deck_core::wsl_launch::DROPPED_ENV;
use deck_workers::places::HOME_ENV;

use super::{Dirs, accounts, own_bin, workers};
use super::session::{SETTINGS, deck_of, load_spec, mark_ended};

/// Sieht `claude` sein `tmux`, gibt es Ratschläge zu dessen Konfiguration und kopiert in dessen
/// Puffer; im Fenster soll es aussehen wie auf dem Laptop. `TERM_PROGRAM` bleibt: ohne es gibt es keine Links.
const HIDDEN_ENV: [&str; 2] = ["TMUX", "TMUX_PANE"];

/// Fährt der Server gerade herunter? Dann endete `claude` nicht, weil der Nutzer es wollte.
fn shutting_down() -> bool {
    let out = Command::new("systemctl").arg("is-system-running").stdin(Stdio::null()).stderr(Stdio::null()).output();
    out.is_ok_and(|o| String::from_utf8_lossy(&o.stdout).trim() == "stopping")
}

/// Ohne UTF-8-Locale zeichnete `claude` Kästen und Umlaute falsch.
fn needs_utf8() -> bool {
    let v = ["LC_ALL", "LC_CTYPE", "LANG"].iter().find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()));
    !v.is_some_and(|v| v.to_lowercase().replace('-', "").contains("utf8"))
}

/// Unter dem Konto der Sitzung. Ohne Angabe (ältere Fassung) bleibt alles, wie es war.
fn sign_in_as(c: &mut Command, dirs: &Dirs, spec: &ServerSpec) {
    let Some(a) = &spec.account else { return };
    c.env(ENV_ID, &a.id);
    // Wie auf dem Laptop: ein einziges Konto braucht keinen Namen in der Statuszeile.
    if !a.only && !a.label.is_empty() {
        c.env(ENV_LABEL, &a.label);
    }
    let Some(p) = accounts::place_of(dirs, a) else { return };
    if let Err(e) = accounts::carry_over(dirs, &p, &spec.cwd) {
        eprintln!("Agent Deck: REMOTE_TRUST_NOT_CARRIED ({:?})", e.kind());
    }
    if let Some(dir) = accounts::config_dir(dirs, &p) {
        c.env("CLAUDE_CONFIG_DIR", dir);
    }
}

/// `deck-worker` im PATH und die Zeile unter der Eingabe. Die Marke bleibt über `/clear` und
/// einen Kontowechsel dieselbe: daran erkennt der Chat seine Arbeiter.
fn with_workers(c: &mut Command, dirs: &Dirs, name: &str) {
    c.env(HOME_ENV, workers::root(dirs, deck_of(name))).env(MARKER_VAR, name);
    let Some(bin) = own_bin() else { return };
    let line = bin.join(LINE_MOD);
    for (key, dir) in [("PATH", Some(bin)), ("CLAUDE_CODE_PLUGIN_DIRS", Some(line).filter(|m| m.is_dir()))] {
        let Some(dir) = dir else { continue };
        let old = std::env::var_os(key).filter(|v| !v.is_empty()).unwrap_or_default();
        if let Ok(all) = std::env::join_paths(std::env::split_paths(&old).filter(|p| *p != dir && !p.as_os_str().is_empty()).chain([dir.clone()])) {
            c.env(key, all);
        }
    }
}

fn claude(dirs: &Dirs, spec: &ServerSpec) -> Command {
    let dir = dirs.session(&spec.name);
    let mut c = Command::new("claude");
    c.arg("--settings").arg(dir.join(SETTINGS));
    if !spec.remote_control.is_empty() {
        c.arg("--remote-control").arg(&spec.remote_control);
    }
    c.args(&spec.args);
    for k in DROPPED_ENV.into_iter().chain(HIDDEN_ENV) {
        c.env_remove(k);
    }
    c.env("AGENT_SLOT", &spec.slot).env(ENV_STATE, dirs.state(&spec.name)).env(ENV_CLAUDE_DIR, &dir).env("COLORTERM", "truecolor");
    sign_in_as(&mut c, dirs, spec);
    with_workers(&mut c, dirs, &spec.name);
    if needs_utf8() {
        c.env("LC_ALL", "C.UTF-8");
    }
    c
}

pub fn run(dirs: &Dirs, name: &str) -> i32 {
    let Some(spec) = load_spec(dirs, name) else {
        eprintln!("Agent Deck: REMOTE_SPEC_MISSING ({name})");
        return 1;
    };
    let l = |de: &'static str, en: &'static str| if spec.english { en } else { de };
    if !Path::new(&spec.cwd).is_dir() || std::env::set_current_dir(&spec.cwd).is_err() {
        println!("{} {}", l("Agent Deck: Diesen Ordner gibt es auf dem Server nicht:", "Agent Deck: This folder does not exist on the server:"), spec.cwd);
        let _ = std::env::set_current_dir(&dirs.home);
    }
    // Arbeiter, die mit dem Chat vom Laptop kamen (`workers::enlist`).
    let own = dirs.clone();
    std::thread::spawn(move || workers::resume_lost(&own));
    match claude(dirs, &spec).status() {
        Ok(s) if s.signal().is_none() && s.code().is_some_and(|c| c < 128) => {
            // Beim Herunterfahren endet `claude` oft ordentlich, kurz bevor es alle trifft.
            std::thread::sleep(Duration::from_secs(1));
            if !shutting_down() {
                mark_ended(dirs, name);
            }
        }
        Ok(_) => {}
        Err(e) => {
            println!("{} ({:?})", l("Agent Deck: Claude Code ist auf dem Server nicht zu finden.", "Agent Deck: Claude Code was not found on the server."), e.kind());
            println!("{}", l("In den Einstellungen des Decks unter „Server“ lässt es sich installieren.", "You can install it in the deck's settings under “Server”."));
            mark_ended(dirs, name);
        }
    }
    let shell = std::env::var("SHELL").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "/bin/bash".into());
    let e = Command::new(shell).arg("-l").exec();
    eprintln!("Agent Deck: {e}");
    1
}
