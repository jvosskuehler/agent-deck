//! `ssh.exe` aufrufen. Genommen wird die Fassung von Windows, nicht die aus Git: nur sie
//! kennt den Schlüsselspeicher von Windows (`ssh-agent`-Dienst).

use std::io::{Read, Write};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use deck_core::remote::host::Host;
use deck_core::remote::launch::{EXIT_SSH, ssh_exit};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Output {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

/// Eine offene Verbindung: Eingabe und Ausgabe des Programms am anderen Ende.
pub struct Link {
    pub input: Box<dyn Write + Send>,
    pub output: Box<dyn Read + Send>,
    /// Beendet die Verbindung und liefert den Exit-Code und die letzte Fehlermeldung.
    pub finish: Box<dyn FnOnce() -> (i32, String) + Send>,
    /// Beendet sie von einem anderen Thread aus.
    pub abort: Box<dyn Fn() + Send + Sync>,
}

pub trait Ssh: Send + Sync {
    fn run(&self, host: &Host, command: &str, stdin: &[u8], timeout: Duration) -> Result<Output, String>;
    fn open(&self, host: &Host, command: &str) -> Result<Link, String>;
    /// `port` des Servers unter 127.0.0.1 auf diesem Rechner, bis die Verbindung endet.
    fn forward(&self, _: &Host, _: u16) -> Result<Link, String> {
        Err("nicht vorgesehen".into())
    }
}

/// Warum eine Verbindung nicht zustande kam.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Problem {
    /// Der Server ist nicht zu erreichen.
    Unreachable,
    /// Er antwortet, lässt aber nicht hinein (Schlüssel, unbekannter Server).
    Access,
    /// Er antwortet, aber nicht so, wie das Deck es braucht.
    Broken,
}

impl Problem {
    pub fn code(self) -> &'static str {
        match self {
            Problem::Unreachable => "REMOTE_UNREACHABLE",
            Problem::Access => "REMOTE_ACCESS_DENIED",
            Problem::Broken => "REMOTE_BROKEN",
        }
    }

    pub fn of(code: i32, stderr: &str) -> Problem {
        let e = stderr.to_lowercase();
        if e.contains("permission denied") || e.contains("host key verification failed") || e.contains("identification has changed") || e.contains("too many authentication") {
            Problem::Access
        } else if code == EXIT_SSH {
            Problem::Unreachable
        } else {
            Problem::Broken
        }
    }
}

/// Woran ssh scheiterte, als fester Begriff fürs Protokoll. Seine Meldung nennt Namen und
/// Adressen und kommt darum nicht hinein.
pub fn exit_text(code: i32, stderr: &str) -> String {
    const KNOWN: &[(&str, &str)] = &[
        ("permission denied", "Anmeldung abgelehnt"),
        ("host key verification failed", "Schlüssel des Servers unbekannt"),
        ("identification has changed", "Schlüssel des Servers geändert"),
        ("too many authentication", "zu viele Anmeldeversuche"),
        ("could not resolve", "Name nicht auflösbar"),
        ("timed out", "Zeitüberschreitung"),
        ("not responding", "Server antwortet nicht mehr"),
        ("connection refused", "Verbindung abgewiesen"),
        ("unreachable", "Netz nicht erreichbar"),
        ("no route", "Netz nicht erreichbar"),
        ("connection reset", "Verbindung abgerissen"),
        ("connection closed", "Verbindung geschlossen"),
        ("closed by remote", "Verbindung geschlossen"),
        ("broken pipe", "Verbindung abgerissen"),
    ];
    let e = stderr.to_lowercase();
    match KNOWN.iter().find(|(sign, _)| e.contains(sign)) {
        Some((_, why)) => format!("ssh Exit {code}: {why}"),
        None if e.trim().is_empty() => format!("ssh Exit {code}, ohne Meldung"),
        None => format!("ssh Exit {code}, andere Meldung"),
    }
}

pub fn ssh_exe() -> PathBuf {
    let system = std::env::var_os("SystemRoot").map(|r| PathBuf::from(r).join("System32").join("OpenSSH").join("ssh.exe"));
    system.filter(|p| p.is_file()).unwrap_or_else(|| PathBuf::from("ssh.exe"))
}

/// Die echte Fassung: versteckt, fragt nie nach etwas (`BatchMode`).
#[derive(Debug, Default, Clone, Copy)]
pub struct RealSsh;

impl RealSsh {
    fn command(host: &Host, extra: &[String], command: &str) -> Result<Command, String> {
        crate::guard::check("ssh aufrufen").map_err(|e| e.to_string())?;
        let mut c = Command::new(ssh_exe());
        c.args(extra).args(host.ssh_args(false, true)).arg(command).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).creation_flags(CREATE_NO_WINDOW);
        Ok(c)
    }
}

fn drain(from: Option<impl Read + Send + 'static>) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut f) = from {
            let _ = f.read_to_end(&mut buf);
        }
        buf
    })
}

impl Ssh for RealSsh {
    fn run(&self, host: &Host, command: &str, stdin: &[u8], timeout: Duration) -> Result<Output, String> {
        let mut child = Self::command(host, &[], command)?.spawn().map_err(|e| format!("ssh nicht startbar ({:?})", e.kind()))?;
        let (out, err) = (drain(child.stdout.take()), drain(child.stderr.take()));
        let (mut input, data) = (child.stdin.take(), stdin.to_vec());
        std::thread::spawn(move || input.as_mut().map(|i| i.write_all(&data)));
        let until = Instant::now() + timeout;
        let code = loop {
            match child.try_wait() {
                Ok(Some(s)) => break ssh_exit(s.code()),
                Ok(None) if Instant::now() < until => std::thread::sleep(Duration::from_millis(30)),
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!("ssh: Zeitlimit {} s", timeout.as_secs()));
                }
            }
        };
        let text = |t: std::thread::JoinHandle<Vec<u8>>| String::from_utf8_lossy(&t.join().unwrap_or_default()).into_owned();
        Ok(Output { code, stdout: text(out), stderr: text(err) })
    }

    fn open(&self, host: &Host, command: &str) -> Result<Link, String> {
        Self::link(host, &[], command)
    }

    fn forward(&self, host: &Host, port: u16) -> Result<Link, String> {
        let extra = ["-o".into(), "ExitOnForwardFailure=yes".into(), "-L".into(), format!("127.0.0.1:{port}:localhost:{port}")];
        // `cat` statt `-N`: endet das Deck, geht seine Eingabe zu und die Verbindung mit ihr.
        Self::link(host, &extra, "cat")
    }
}

impl RealSsh {
    fn link(host: &Host, extra: &[String], command: &str) -> Result<Link, String> {
        let mut child = Self::command(host, extra, command)?.spawn().map_err(|e| format!("ssh nicht startbar ({:?})", e.kind()))?;
        let err = drain(child.stderr.take());
        let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else { return Err("ssh ohne Ein- und Ausgabe".into()) };
        let child = std::sync::Arc::new(std::sync::Mutex::new(child));
        let ours = child.clone();
        Ok(Link {
            input: Box::new(input),
            output: Box::new(output),
            finish: Box::new(move || {
                let mut c = child.lock().unwrap_or_else(|e| e.into_inner());
                // Die Ausgabe ist zu, ssh ist also fertig oder hängt.
                let until = Instant::now() + Duration::from_secs(3);
                while matches!(c.try_wait(), Ok(None)) && Instant::now() < until {
                    std::thread::sleep(Duration::from_millis(20));
                }
                let _ = c.kill();
                let code = ssh_exit(c.wait().ok().and_then(|s| s.code()));
                (code, String::from_utf8_lossy(&err.join().unwrap_or_default()).into_owned())
            }),
            abort: Box::new(move || {
                let _ = ours.lock().unwrap_or_else(|e| e.into_inner()).kill();
            }),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reason_tells_a_missing_key_from_a_dead_server() {
        assert_eq!(Problem::of(255, "dev@box: Permission denied (publickey)."), Problem::Access);
        assert_eq!(Problem::of(255, "Host key verification failed."), Problem::Access);
        assert_eq!(Problem::of(255, "ssh: connect to host box port 22: Connection timed out"), Problem::Unreachable);
        assert_eq!(Problem::of(1, "sh: bash: not found"), Problem::Broken);
    }

    #[test]
    fn the_log_names_why_ssh_ended_without_names_or_addresses() {
        assert_eq!(exit_text(255, "ssh: connect to host box.firma port 22: Connection timed out"), "ssh Exit 255: Zeitüberschreitung");
        assert_eq!(exit_text(255, "client_loop: send disconnect: Connection reset"), "ssh Exit 255: Verbindung abgerissen");
        assert_eq!(exit_text(255, " "), "ssh Exit 255, ohne Meldung");
        assert_eq!(exit_text(1, "geheim"), "ssh Exit 1, andere Meldung");
    }

    #[test]
    fn unit_tests_never_open_a_connection() {
        let h = Host::parse("box").unwrap();
        assert!(RealSsh.run(&h, "true", b"", Duration::from_secs(1)).is_err());
        assert!(RealSsh.open(&h, "true").is_err());
    }
}
