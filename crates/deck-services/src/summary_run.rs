//! `claude` für das Lagebild aufrufen: Prozess starten, Prompt hinein, Antwort heraus,
//! im Fehler der Grund. Wann und wie oft gefragt wird, steht in `summary.rs`.

use std::io::{Read, Write};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use deck_win::which;

use crate::guard;

/// Kein aufblitzendes Konsolenfenster für `claude`.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Ruft `claude` und liefert die reine Textantwort; `None` bei jedem Fehler.
pub trait ClaudeRunner: Send + Sync {
    fn run(&self, prompt: &str, model: &str, timeout: Duration, cwd: &Path) -> Option<String>;

    /// Wie [`run`](Self::run) mit der Anmeldung aus diesem Konfigurationsordner (`None` =
    /// die des Decks selbst, also das Hauptkonto); im Fehler der Grund in einer Zeile.
    fn run_as(&self, prompt: &str, model: &str, timeout: Duration, cwd: &Path, _config_dir: Option<&Path>) -> Result<String, String> {
        self.run(prompt, model, timeout, cwd).ok_or_else(String::new)
    }
}

/// Die echte Fassung: `claude -p --safe-mode --no-session-persistence --model <m>`.
/// safe-mode schaltet CLAUDE.md, Skills, Hooks, MCP und Plugins ab (schnell, kein
/// agentisches Tool-Loopen); OAuth-Anmeldung und Modellwahl bleiben.
#[derive(Debug, Default, Clone, Copy)]
pub struct ClaudeCli;

impl ClaudeRunner for ClaudeCli {
    fn run(&self, prompt: &str, model: &str, timeout: Duration, cwd: &Path) -> Option<String> {
        self.run_as(prompt, model, timeout, cwd, None).ok()
    }

    fn run_as(&self, prompt: &str, model: &str, timeout: Duration, cwd: &Path, config_dir: Option<&Path>) -> Result<String, String> {
        guard::check("claude aufrufen").map_err(|e| e.to_string())?;
        let exe = which::claude(&deck_core::paths::home_dir()).ok_or("claude nicht gefunden")?;
        let _ = std::fs::create_dir_all(cwd);
        let mut cmd = Command::new(exe);
        cmd.args(["-p", "--safe-mode", "--no-session-persistence", "--model", model]).current_dir(cwd);
        // Ohne Konto bleibt die Umgebung, wie sie ist: wer `CLAUDE_CONFIG_DIR` selbst
        // gesetzt hat, hat dort sein Hauptkonto.
        if let Some(dir) = config_dir {
            cmd.env("CLAUDE_CONFIG_DIR", dir);
        }
        run_piped(cmd, prompt, timeout)
    }
}

/// Dasselbe mit dem `claude` der WSL-Distro, in der die Agenten laufen (dort ist es
/// angemeldet; unter Windows gibt es in der Team-Ausgabe gar keins). Die Login-Shell
/// (`bash -lic`) findet es wie das Startskript der Agenten, auch über nvm.
#[derive(Debug, Clone)]
pub struct WslClaude {
    pub distro: String,
}

impl ClaudeRunner for WslClaude {
    fn run(&self, prompt: &str, model: &str, timeout: Duration, _cwd: &Path) -> Option<String> {
        guard::check("claude aufrufen").ok()?;
        let mut cmd = Command::new("wsl.exe");
        cmd.args(["-d", &self.distro, "--cd", "~", "-e", "bash", "-lic", r#"exec claude "$@""#, "claude"]);
        cmd.args(["-p", "--safe-mode", "--no-session-persistence", "--model", model]);
        run_piped(cmd, prompt, timeout).ok()
    }
}

/// Alles lesen, in einem eigenen Thread: ein voller Puffer darf den Prozess nicht
/// festhalten, während auf ihn gewartet wird.
pub(crate) fn drain(mut pipe: impl Read + Send + 'static) -> Receiver<Vec<u8>> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = pipe.read_to_end(&mut buf);
        let _ = tx.send(buf);
    });
    rx
}

/// Was der beendete Prozess geschrieben hat. Mit Frist: erbt ein Enkelprozess die Pipe und
/// läuft weiter, kommt ihr Ende nie.
pub(crate) fn drained(rx: &Receiver<Vec<u8>>) -> Vec<u8> {
    rx.recv_timeout(Duration::from_secs(3)).unwrap_or_default()
}

/// Der Grund eines Fehlschlags als feste Art. Der Wortlaut von `claude` bleibt draußen:
/// er kann Text aus dem Chat tragen, und der gehört nicht ins Protokoll.
fn reason(code: Option<i32>, stderr: &[u8], stdout: &[u8]) -> String {
    let said = format!("{} {}", String::from_utf8_lossy(stderr), String::from_utf8_lossy(stdout)).to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| said.contains(w));
    if has(&["limit"]) {
        "Limit erreicht".into()
    } else if has(&["log in", "login", "logged out", "authenticat", "unauthorized"]) {
        "nicht angemeldet".into()
    } else if has(&["network", "enotfound", "econn", "fetch failed", "offline"]) {
        "keine Verbindung".into()
    } else {
        format!("Exit-Code {}", code.unwrap_or(-1))
    }
}

/// `cmd` starten, `prompt` auf stdin, stdout als Text; im Fehler der Grund.
pub(crate) fn run_piped(mut cmd: Command, prompt: &str, timeout: Duration) -> Result<String, String> {
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| format!("startet nicht: {:?}", e.kind()))?;
    let pipes = (child.stdin.take(), child.stdout.take(), child.stderr.take());
    let (Some(mut stdin), Some(stdout), Some(stderr)) = pipes else {
        let _ = child.kill();
        let _ = child.wait();
        return Err("keine Verbindung zum Prozess".into());
    };
    let input = prompt.as_bytes().to_vec();
    std::thread::spawn(move || {
        let _ = stdin.write_all(&input);
    });
    let (out, err) = (drain(stdout), drain(stderr));
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break Some(s),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(100)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let (out, err) = (drained(&out), drained(&err));
    match status {
        Some(s) if s.success() => Ok(String::from_utf8_lossy(&out).into_owned()),
        Some(s) => Err(reason(s.code(), &err, &out)),
        None => Err("Zeitlimit".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::reason;

    #[test]
    fn the_log_gets_the_kind_of_failure_and_never_what_claude_said() {
        assert_eq!(reason(Some(1), b"", b"You've hit your weekly limit \xc2\xb7 resets Dec 8"), "Limit erreicht");
        assert_eq!(reason(Some(1), b"Invalid API key \xc2\xb7 Please run /login", b""), "nicht angemeldet");
        assert_eq!(reason(Some(1), b"TypeError: fetch failed", b""), "keine Verbindung");
        assert_eq!(reason(Some(3), b"", b"Der Patient Meier hat ..."), "Exit-Code 3");
        assert_eq!(reason(None, b"", b""), "Exit-Code -1");
    }
}
