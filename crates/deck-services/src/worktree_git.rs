//! git aufrufen: unter Windows direkt, für Agenten in WSL durch `wsl.exe` in der Distro,
//! für Agenten auf dem Server über ssh.

use std::io::Read;
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use deck_core::worktree_cleanup::Place;

use crate::remote::hub::Hub;
use crate::wsl_cli::WslCli;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// `git fetch` über ein langsames Netz; danach gilt die Antwort als „unklar“.
const TIMEOUT: Duration = Duration::from_secs(90);

/// git in `dir` ausführen, dort wo `place` sagt: (Exit-Code, stdout). `Err` = nicht
/// startbar, nicht zu erreichen oder Zeitlimit.
pub trait GitCli: Send + Sync {
    fn git(&self, place: &Place, dir: &str, args: &[&str]) -> Result<(i32, String), String>;
}

/// Die echte Fassung. Nie fragen: ohne gespeicherte Anmeldung scheitert `fetch` still,
/// statt ein Anmeldefenster aufzumachen.
pub struct RealGit {
    pub wsl: Arc<dyn WslCli>,
    /// Kommt erst dazu, wenn der Remote-Modus startet.
    pub server: Arc<OnceLock<Hub>>,
}

impl GitCli for RealGit {
    fn git(&self, place: &Place, dir: &str, args: &[&str]) -> Result<(i32, String), String> {
        crate::guard::check("git aufrufen").map_err(|e| e.to_string())?;
        if let Place::Server { host, .. } = place {
            return self.server.get().ok_or("REMOTE_NOT_CONFIGURED")?.git(host, dir, args, TIMEOUT);
        }
        if let Place::Wsl { distro, .. } = place {
            let mut a: Vec<String> = ["-d", distro, "-e", "env", "GIT_TERMINAL_PROMPT=0", "git", "-C", dir].iter().map(|s| s.to_string()).collect();
            a.extend(args.iter().map(|s| s.to_string()));
            return self.wsl.run(&a, TIMEOUT).map(|(code, out)| (code, String::from_utf8_lossy(&out).into_owned()));
        }
        let mut child = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GCM_INTERACTIVE", "never")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| format!("git nicht startbar: {}", e.kind()))?;
        let mut out = child.stdout.take();
        let reader = std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(o) = out.as_mut() {
                let _ = o.read_to_end(&mut buf);
            }
            buf
        });
        let deadline = Instant::now() + TIMEOUT;
        let status = loop {
            match child.try_wait() {
                Ok(Some(s)) => break Some(s),
                Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(30)),
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
            }
        };
        let bytes = reader.join().unwrap_or_default();
        status
            .map(|s| (s.code().unwrap_or(1), String::from_utf8_lossy(&bytes).into_owned()))
            .ok_or_else(|| format!("git: Zeitlimit {} s", TIMEOUT.as_secs()))
    }
}
