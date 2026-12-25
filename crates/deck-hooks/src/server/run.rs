//! `deck-server run <name>`: läuft in der `tmux`-Sitzung und startet dort `claude`, wie
//! `wt_agent.ps1` im Windows-Fenster. Danach bleibt eine Shell stehen.

use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use deck_core::accounts::{ENV_ID, ENV_LABEL};
use deck_core::remote::launch::ServerSpec;
use deck_core::wsl::{ENV_CLAUDE_DIR, ENV_STATE};
use deck_core::wsl_launch::DROPPED_ENV;

use super::{Dirs, accounts};
use super::session::{SETTINGS, load_spec, mark_ended};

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
    if !a.label.is_empty() {
        c.env(ENV_LABEL, &a.label);
    }
    if let Some(dir) = accounts::place_of(dirs, a).and_then(|p| accounts::config_dir(dirs, &p)) {
        accounts::carry_over(dirs, &dir, &spec.cwd);
        c.env("CLAUDE_CONFIG_DIR", dir);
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
    for k in DROPPED_ENV {
        c.env_remove(k);
    }
    c.env("AGENT_SLOT", &spec.slot).env(ENV_STATE, dirs.state(&spec.name)).env(ENV_CLAUDE_DIR, &dir).env("COLORTERM", "truecolor");
    sign_in_as(&mut c, dirs, spec);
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
