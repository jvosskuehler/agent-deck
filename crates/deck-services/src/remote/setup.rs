//! Einrichten im Einstellungsfenster: den Server und seine Ordner prüfen.

use std::time::Duration;

use deck_core::remote::host::Host;
use deck_core::remote::probe::{Facts, SCRIPT, parse};

use super::ssh::{Problem, Ssh, exit_text};

pub fn probe(ssh: &dyn Ssh, host: &Host) -> Result<Facts, (Problem, String)> {
    let out = ssh.run(host, "sh -s", SCRIPT.replace('\r', "").as_bytes(), Duration::from_secs(60)).map_err(|e| (Problem::Unreachable, e))?;
    match parse(&out.stdout) {
        Some(f) => Ok(f),
        None if out.code == 0 => Err((Problem::Broken, "Antwort unvollständig".into())),
        None => Err((Problem::of(out.code, &out.stderr), exit_text(out.code, &out.stderr))),
    }
}

/// Gibt es den Ordner auf dem Server? `path` reist über stdin, an keiner Shell vorbei.
pub fn folder_exists(ssh: &dyn Ssh, host: &Host, path: &str) -> Result<bool, String> {
    let out = ssh.run(host, "sh -c 'IFS= read -r d; [ -d \"$d\" ] && echo agentdeck:dir'", format!("{path}\n").as_bytes(), Duration::from_secs(30))?;
    if out.code == deck_core::remote::launch::EXIT_SSH {
        return Err(Problem::of(out.code, &out.stderr).code().into());
    }
    Ok(out.stdout.contains("agentdeck:dir"))
}
