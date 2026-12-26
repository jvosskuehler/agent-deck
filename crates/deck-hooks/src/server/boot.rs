//! Nach einem Neustart des Servers: offene Sessions wieder öffnen, auch wenn der Laptop
//! aus ist. Dafür legt das Deck einen systemd-Dienst des Nutzers an.

use std::fs;
use std::process::{Command, Stdio};
use std::time::Duration;

use super::session::{self, ended, load_spec};
use super::tmux::Tmux;
use super::{Dirs, own_bin, workers};

const UNIT: &str = "agent-deck-sessions.service";
/// `KillMode=process`: die `tmux`-Sitzungen gehören zu diesem Dienst und sollen ein
/// Beenden des Dienstes überleben.
const UNIT_TEXT: &str = "[Unit]
Description=Agent Deck: reopen sessions after a restart

[Service]
Type=oneshot
RemainAfterExit=yes
KillMode=process
ExecStart=%h/.local/share/agent-deck/bin/current/deck-server boot

[Install]
WantedBy=default.target
";
/// So lange bleiben Reste beendeter Sitzungen und alte Fassungen liegen.
const KEEP: Duration = Duration::from_secs(7 * 24 * 3600);

fn quiet(cmd: &str, args: &[&str]) -> bool {
    Command::new(cmd).args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
}

pub fn boot(dirs: &Dirs) {
    let tmux = Tmux::new(dirs);
    let running = tmux.list();
    for name in dirs.names("").into_iter().filter(|n| !running.contains(n) && !ended(dirs, n)) {
        let Some(spec) = load_spec(dirs, &name) else { continue };
        if let Err(e) = session::prepare(dirs, &spec).and_then(|()| session::start(dirs, &tmux, &name)) {
            eprintln!("REMOTE_BOOT_FAILED {name}: {e}");
        }
    }
    workers::resume_lost(dirs);
}

/// Dienst eintragen und `bin/current` auf diese Fassung zeigen lassen. Ohne systemd
/// geschieht nichts; dann gehen die Sessions auf, sobald sich ein Deck verbindet.
pub fn install(dirs: &Dirs) {
    let Some(bin) = own_bin() else { return };
    let link = dirs.base().join("bin").join("current");
    if fs::read_link(&link).ok().as_ref() != Some(&bin) {
        let tmp = link.with_extension("new");
        let _ = fs::remove_file(&tmp);
        if std::os::unix::fs::symlink(&bin, &tmp).is_ok() {
            let _ = fs::rename(&tmp, &link);
        }
    }
    let unit = dirs.home.join(".config/systemd/user").join(UNIT);
    if fs::read_to_string(&unit).ok().as_deref() == Some(UNIT_TEXT) || !quiet("systemctl", &["--user", "show-environment"]) {
        return;
    }
    let _ = unit.parent().map(fs::create_dir_all);
    if deck_core::paths::atomic_write(&unit, UNIT_TEXT.as_bytes()).is_ok() {
        quiet("systemctl", &["--user", "daemon-reload"]);
        quiet("systemctl", &["--user", "enable", UNIT]);
        // Ohne „linger“ liefe der Dienst erst bei der nächsten Anmeldung. Manche Server
        // erlauben das nur Administratoren; dann steht der Befehl im Einstellungsfenster.
        quiet("loginctl", &["enable-linger"]);
    }
}

fn old(p: &std::path::Path) -> bool {
    fs::metadata(p).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|a| a > KEEP)
}

/// Reste entfernen: Ordner längst beendeter Sitzungen und Fassungen, die keine mehr nutzt.
pub fn prune(dirs: &Dirs, tmux: &Tmux) {
    let running = tmux.list();
    let mut used = String::new();
    for name in dirs.names("") {
        let dir = dirs.session(&name);
        if !running.contains(&name) && ended(dirs, &name) && old(&dir) {
            let _ = fs::remove_dir_all(&dir);
        } else {
            used += &fs::read_to_string(dir.join(session::SETTINGS)).unwrap_or_default();
        }
    }
    let own = own_bin();
    for e in fs::read_dir(dirs.base().join("bin")).into_iter().flatten().flatten() {
        let (path, stamp) = (e.path(), e.file_name().to_string_lossy().into_owned());
        let real = e.file_type().is_ok_and(|t| t.is_dir());
        if real && Some(&path) != own.as_ref() && !used.contains(&format!("/bin/{stamp}/")) && old(&path) {
            let _ = fs::remove_dir_all(&path);
        }
    }
}
