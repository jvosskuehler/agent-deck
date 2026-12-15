//! Die echten Seiten des Selbst-Updates: GitHub über ureq, Installer über PowerShell 5.1.

use std::io::Read;
use std::path::Path;
use std::time::Duration;

use serde_json::Value;

use super::{Launcher, ReleaseSource};
use crate::guard;

pub struct UreqReleases {
    agent: ureq::Agent,
}

impl UreqReleases {
    pub fn new() -> UreqReleases {
        // Zertifikate und Proxy von Windows, wie beim Usage-Abruf (`usage/fetch.rs`).
        let tls = ureq::tls::TlsConfig::builder()
            .provider(ureq::tls::TlsProvider::NativeTls)
            .root_certs(ureq::tls::RootCerts::PlatformVerifier)
            .build();
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(600)))
            .timeout_connect(Some(Duration::from_secs(20)))
            .http_status_as_error(false)
            .tls_config(tls)
            .build()
            .into();
        UreqReleases { agent }
    }
}

impl Default for UreqReleases {
    fn default() -> Self {
        UreqReleases::new()
    }
}

const USER_AGENT: &str = "agent-deck-updater";

impl ReleaseSource for UreqReleases {
    fn latest(&self, repo: &str) -> Result<Value, String> {
        guard::check("GitHub fragen").map_err(|e| e.to_string())?;
        let url = format!("https://api.github.com/repos/{repo}/releases/latest");
        let mut resp = self
            .agent
            .get(&url)
            .header("User-Agent", USER_AGENT)
            .header("Accept", "application/vnd.github+json")
            .call()
            .map_err(|e| format!("Netz: {e}"))?;
        let status = resp.status().as_u16();
        if status != 200 {
            return Err(format!("HTTP {status}"));
        }
        let body = resp.body_mut().read_to_string().map_err(|e| format!("Antwort: {e}"))?;
        serde_json::from_str(&body).map_err(|_| "Antwort ist kein JSON".into())
    }

    fn download(&self, url: &str, dest: &Path) -> Result<u64, String> {
        guard::check("Update laden").map_err(|e| e.to_string())?;
        let mut resp = self.agent.get(url).header("User-Agent", USER_AGENT).call().map_err(|e| format!("Netz: {e}"))?;
        let status = resp.status().as_u16();
        if status != 200 {
            return Err(format!("HTTP {status}"));
        }
        let tmp = dest.with_extension("part");
        let mut file = std::fs::File::create(&tmp).map_err(|e| format!("Datei: {e}"))?;
        let mut reader = resp.body_mut().with_config().limit(200 * 1024 * 1024).reader();
        let n = std::io::copy(&mut reader.by_ref(), &mut file).map_err(|e| format!("Laden: {e}"))?;
        drop(file);
        std::fs::rename(&tmp, dest).map_err(|e| format!("Datei: {e}"))?;
        Ok(n)
    }
}

/// `powershell.exe` (5.1 gibt es auf jedem Windows) unsichtbar, in eigener Prozessgruppe
/// und ohne Bindung an das Deck: der Installer beendet das Deck und startet es neu.
pub struct PowerShellLauncher;

impl Launcher for PowerShellLauncher {
    fn run(&self, script: &Path, zip: &Path, log: &Path) -> Result<(), String> {
        guard::check("Installer starten").map_err(|e| e.to_string())?;
        let quote = |p: &Path| format!("'{}'", p.to_string_lossy().replace('\'', "''"));
        let command = format!("& {} -Package {} -NonInteractive *> {}", quote(script), quote(zip), quote(log));
        let mut cmd = std::process::Command::new("powershell.exe");
        cmd.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &command]);
        if let Some(dir) = script.parent() {
            cmd.current_dir(dir);
        }
        cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
            const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
            cmd.creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP | CREATE_BREAKAWAY_FROM_JOB);
            if cmd.spawn().is_ok() {
                return Ok(());
            }
            // Ein Job, der kein Ausbrechen erlaubt, lehnt die Flagge ab; dann ohne.
            cmd.creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);
        }
        cmd.spawn().map(|_| ()).map_err(|e| format!("PowerShell: {e}"))
    }
}
