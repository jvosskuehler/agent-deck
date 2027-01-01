//! Ein abgelaufenes Access-Token erneuern lassen, damit auch ein Konto ohne laufenden Chat
//! seine Auslastung zeigt.
//!
//! Das Token der CLI gilt acht Stunden, die Anmeldung dahinter Wochen. Erneuert wird es
//! nur von Claude Code selbst, und nur solange dort jemand arbeitet: ein gerade nicht
//! gewähltes Konto (auch eines, dessen Chats alle auf dem Server laufen) stand darum nach
//! acht Stunden ohne Token da.
//!
//! Das Deck rührt die Anmeldung nie selbst an: beim Erneuern wechselt auch das
//! Refresh Token, und zwei Schreiber meldeten einander ab. Es ruft `claude -p` mit
//! `/usage`: der Befehl läuft ohne Modell, verbraucht nichts und öffnet kein
//! 5-Stunden-Fenster. `claude auth status` erneuert nicht.

use std::path::PathBuf;
use std::process::Command;
use std::sync::Mutex;
use std::time::Duration;

use deck_win::which;
use serde_json::Value;

use super::shared::{LOG_FILE, default_dir};
use crate::fsutil::read_shared;
use crate::guard;
use crate::logfile::{LogFile, Rotate};
use crate::summary_run::run_piped;

const PROMPT: &str = "/usage";
const ARGS: [&str; 3] = ["-p", "--safe-mode", "--no-session-persistence"];
const TIMEOUT: Duration = Duration::from_secs(90);
/// Wartezeit (s) nach dem ersten, zweiten, … Fehlschlag; die letzte gilt weiter.
const WAITS: [f64; 4] = [60.0, 300.0, 900.0, 3600.0];

/// Nach dem Standby sind alle Konten zugleich abgelaufen; erneuert wird nacheinander.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// Was die `.credentials.json` über die Anmeldung sagt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Login {
    /// Keine, oder auch ihre lange Frist ist vorbei: hier hilft nur neu anmelden.
    Gone,
    Valid,
    /// Das Access-Token ist abgelaufen, die Anmeldung gilt noch.
    Expired,
}

pub fn login_of(data: &Value, now_ms: f64) -> Login {
    let Some(o) = data.get("claudeAiOauth") else { return Login::Gone };
    let time = |k: &str| o.get(k).and_then(Value::as_f64);
    let has_refresh = o.get("refreshToken").and_then(Value::as_str).is_some_and(|t| !t.is_empty());
    if time("expiresAt").is_none_or(|t| t > now_ms) {
        Login::Valid
    } else if has_refresh && time("refreshTokenExpiresAt").is_none_or(|t| t > now_ms) {
        Login::Expired
    } else {
        Login::Gone
    }
}

/// Lässt Claude Code die Anmeldung eines Kontos erneuern; im Fehler der Grund.
pub trait Renewer: Send + Sync {
    fn renew(&self) -> Result<(), String>;
}

/// Wessen `claude` gefragt wird.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClaudeOf {
    /// Das Konto der Umgebung des Decks.
    Main,
    /// Ein weiteres Konto: sein Konfigurationsordner.
    Dir(PathBuf),
    /// Das `claude` in dieser WSL-Distro.
    Wsl(String),
}

impl Renewer for ClaudeOf {
    fn renew(&self) -> Result<(), String> {
        guard::check("Anmeldung erneuern").map_err(|e| e.to_string())?;
        let mut cmd = match self {
            ClaudeOf::Wsl(distro) => {
                let mut c = Command::new("wsl.exe");
                c.args(["-d", distro, "--cd", "~", "-e", "bash", "-lic", r#"exec claude "$@""#, "claude"]);
                c
            }
            _ => Command::new(which::claude(&deck_core::paths::home_dir()).ok_or("claude nicht gefunden")?),
        };
        cmd.args(ARGS);
        if let ClaudeOf::Dir(dir) = self {
            cmd.env("CLAUDE_CONFIG_DIR", dir);
        }
        if !matches!(self, ClaudeOf::Wsl(_)) {
            let cwd = default_dir();
            let _ = std::fs::create_dir_all(&cwd);
            cmd.current_dir(cwd);
        }
        run_piped(cmd, PROMPT, TIMEOUT).map(|_| ())
    }
}

#[derive(Default)]
struct Tries {
    failed: u32,
    next: f64,
}

/// Wacht über die Anmeldung eines Kontos.
pub struct Renewal {
    credentials: PathBuf,
    claude: Box<dyn Renewer>,
    log: LogFile,
    tries: Mutex<Tries>,
}

impl Renewal {
    /// `dir` ist der Cache-Ordner des Kontos: das Protokoll steht neben dem der Abrufe.
    pub fn new(credentials: PathBuf, claude: Box<dyn Renewer>, dir: PathBuf) -> Renewal {
        let log = LogFile::new(dir.join(LOG_FILE), 131_072, Rotate::KeepTail(300)).with_prefix(format!("  pid={}  ", std::process::id()));
        Renewal { credentials, claude, log, tries: Mutex::default() }
    }

    pub fn login(&self, now: f64) -> Login {
        let data = read_shared(&self.credentials, 1, Duration::ZERO).ok().and_then(|raw| serde_json::from_slice::<Value>(&raw).ok());
        data.map_or(Login::Gone, |d| login_of(&d, now * 1000.0))
    }

    /// Vor jedem Blick auf die Auslastung: ist das Token abgelaufen, erneuern lassen.
    /// `force` (Klick des Nutzers) übergeht die Wartezeit nach einem Fehlschlag.
    pub fn ensure(&self, clock: &dyn Fn() -> f64, force: bool) {
        let mut tries = self.tries.lock().unwrap_or_else(|e| e.into_inner());
        if self.login(clock()) != Login::Expired {
            *tries = Tries::default();
            return;
        }
        if !force && clock() < tries.next {
            return;
        }
        let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let result = self.claude.renew();
        // Ob es geklappt hat, sagt nur die Datei: `claude` endet auch ohne Netz mit 0.
        if self.login(clock()) == Login::Valid {
            let before = if tries.failed > 0 { format!(" (nach {} Fehlschlägen)", tries.failed) } else { String::new() };
            self.log.note(&format!("Anmeldung erneuert{before}"));
            *tries = Tries::default();
            return;
        }
        let wait = WAITS[(tries.failed as usize).min(WAITS.len() - 1)];
        if tries.failed == 0 {
            let why = result.err().unwrap_or_else(|| "Token bleibt abgelaufen".into());
            self.log.note(&format!("USAGE_RENEW_FAILED Anmeldung nicht erneuert: {why}, nächster Versuch in {}s", wait as i64));
        }
        *tries = Tries { failed: tries.failed + 1, next: clock() + wait };
    }
}

#[cfg(test)]
#[path = "renew_tests.rs"]
mod tests;
