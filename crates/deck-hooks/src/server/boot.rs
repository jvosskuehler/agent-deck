//! Nach einem Neustart des Servers: offene Sessions wieder öffnen, auch wenn der Laptop
//! aus ist. Dafür legt das Deck einen systemd-Dienst des Nutzers an.

use std::fs;
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime};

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
/// So lange ohne Lebenszeichen gilt eine Sitzung ohne `tmux` als verschwunden.
const GONE: Duration = Duration::from_secs(3600);
/// So lange bleiben Reste beendeter Sitzungen und alte Fassungen liegen.
const KEEP: Duration = Duration::from_secs(7 * 24 * 3600);

/// Über ssh ohne Anmeldesitzung fehlt `XDG_RUNTIME_DIR`; `systemctl --user` findet den Nutzerdienst dann nicht.
fn runtime_dir() -> Option<std::path::PathBuf> {
    if std::env::var_os("XDG_RUNTIME_DIR").is_some() {
        return None;
    }
    let uid = fs::metadata("/proc/self").ok().map(|m| std::os::unix::fs::MetadataExt::uid(&m))?;
    Some(std::path::PathBuf::from(format!("/run/user/{uid}"))).filter(|d| d.is_dir())
}

/// Das Home, aus dem der Nutzerdienst seine Einträge liest; `None` = er antwortet nicht.
fn manager_home() -> Option<std::path::PathBuf> {
    let out = tool("systemctl").args(["--user", "show-environment"]).stdin(Stdio::null()).stderr(Stdio::null()).output().ok().filter(|o| o.status.success())?;
    String::from_utf8_lossy(&out.stdout).lines().find_map(|l| l.strip_prefix("HOME=").map(Into::into))
}

fn tool(cmd: &str) -> Command {
    let mut c = Command::new(cmd);
    c.envs(runtime_dir().map(|d| ("XDG_RUNTIME_DIR", d)));
    c
}

fn quiet(cmd: &str, args: &[&str]) -> bool {
    tool(cmd).args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
}

pub fn boot(dirs: &Dirs) {
    let tmux = Tmux::new(dirs);
    let running = tmux.list();
    for name in dirs.names("").into_iter().filter(|n| !running.contains(n) && !ended(dirs, n) && !session::gone(dirs, n)) {
        let Some(spec) = load_spec(dirs, &name) else { continue };
        if let Err(e) = session::prepare(dirs, &spec).and_then(|()| session::start(dirs, &tmux, &name)) {
            eprintln!("REMOTE_BOOT_FAILED {name}: {e}");
        }
    }
    workers::resume_lost(dirs);
}

/// Dienst eintragen und `bin/current` auf diese Fassung zeigen lassen. Ohne systemd
/// geschieht nichts; dann gehen die Sessions auf, sobald sich ein Deck verbindet. `Err` = der
/// Schritt, an dem es scheiterte.
pub fn install(dirs: &Dirs) -> Result<(), &'static str> {
    let Some(bin) = own_bin() else { return Ok(()) };
    let link = dirs.base().join("bin").join("current");
    if fs::read_link(&link).ok().as_ref() != Some(&bin) {
        let tmp = link.with_extension("new");
        let _ = fs::remove_file(&tmp);
        if std::os::unix::fs::symlink(&bin, &tmp).is_ok() {
            let _ = fs::rename(&tmp, &link);
        }
    }
    let unit = dirs.home.join(".config/systemd/user").join(UNIT);
    let enabled = unit.with_file_name("default.target.wants").join(UNIT);
    let current = fs::read_to_string(&unit).ok().as_deref() == Some(UNIT_TEXT) && enabled.symlink_metadata().is_ok();
    if current || !std::path::Path::new("/run/systemd/system").is_dir() {
        return Ok(());
    }
    match manager_home() {
        None => return Err("systemctl --user"),
        // Dieser Dienst liest einen anderen Ordner: ein fremdes `HOME`, etwa in Tests.
        Some(home) if home != dirs.home => return Ok(()),
        Some(_) => {}
    }
    let _ = unit.parent().map(fs::create_dir_all);
    deck_core::paths::atomic_write(&unit, UNIT_TEXT.as_bytes()).map_err(|_| "write")?;
    if !quiet("systemctl", &["--user", "daemon-reload"]) || !quiet("systemctl", &["--user", "enable", UNIT]) {
        return Err("systemctl enable");
    }
    // Ohne „linger“ liefe der Dienst erst bei der nächsten Anmeldung. Manche Server
    // erlauben das nur Administratoren; dann steht der Befehl im Einstellungsfenster.
    quiet("loginctl", &["enable-linger"]);
    Ok(())
}

/// Seit wann der Server läuft.
fn booted() -> Option<SystemTime> {
    let up: f64 = fs::read_to_string("/proc/uptime").ok()?.split_whitespace().next()?.parse().ok()?;
    SystemTime::now().checked_sub(Duration::from_secs_f64(up))
}

/// Verschwand die Sitzung, während der Server lief? Dann beendete sie jemand, oder sie
/// stürzte ab; nur was der Neustart selbst traf, geht danach von selbst wieder auf.
fn died_before(last_used: SystemTime, booted: SystemTime, now: SystemTime) -> bool {
    last_used > booted && now.duration_since(last_used).is_ok_and(|a| a > GONE)
}

fn last_used(dirs: &Dirs, name: &str) -> Option<SystemTime> {
    let at = |p: std::path::PathBuf| fs::metadata(p).and_then(|m| m.modified()).ok();
    at(dirs.session(name)).max(at(dirs.state(name)))
}

fn old(p: &std::path::Path) -> bool {
    fs::metadata(p).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|a| a > KEEP)
}

/// Reste entfernen: Ordner längst beendeter Sitzungen und Fassungen, die keine mehr nutzt.
pub fn prune(dirs: &Dirs, tmux: &Tmux) {
    let running = tmux.list();
    let mut used = String::new();
    let (booted, now) = (booted(), SystemTime::now());
    for name in dirs.names("") {
        let dir = dirs.session(&name);
        let lost = || last_used(dirs, &name).zip(booted).is_some_and(|(at, up)| died_before(at, up, now));
        if !running.contains(&name) && !session::gone(dirs, &name) && lost() {
            session::mark_gone(dirs, &name);
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_counts_as_over_only_when_it_died_while_the_server_kept_running() {
        let at = |s: u64| SystemTime::UNIX_EPOCH + Duration::from_secs(s);
        let (boot, now) = (at(100_000), at(200_000));
        assert!(died_before(at(150_000), boot, now), "Stunden weg, der Server lief durch");
        assert!(!died_before(at(90_000), boot, now), "der Neustart hat sie beendet: wieder öffnen");
        assert!(!died_before(at(199_000), boot, now), "gerade erst: ihr Fenster holt sie zurück");
    }
}
