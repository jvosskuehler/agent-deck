//! Was der Windows-Terminal-Host ([`crate::wt_host::WtHost`]) von außen bekommt: die
//! Programme und Pfade zum Öffnen eines Agenten und die Wirkungen nach außen (Fenster,
//! Prozesse, Konsole, Starten von `wt.exe`), gebündelt und in Tests durch Attrappen
//! ersetzbar.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use deck_core::claude::settings::read_values;
use deck_core::i18n::Lang;
use deck_core::paths::{STANDBY_RULE_FILE, WT_HOSTS_FILE};
use deck_core::remote::Remote;
use deck_core::remote::accounts::ServerAccount;
use deck_core::remote::launch::{ServerSpec, WindowSpec, carried_settings, encode};
use deck_core::remote::slots::server_slot;
use deck_core::restore::Env;
use deck_core::wsl::{AgentEnv, Wsl};
use deck_core::wt;
use deck_services::remote::hub::Hub;
use deck_win::effects::{ConsoleInput, Desktop, Processes};
use deck_win::which::which;

/// Startet `wt.exe`. Eigener Trait, damit Tests nie ein Terminal öffnen.
pub trait Launcher: Send + Sync {
    fn launch(&self, argv: &[String]) -> bool;
}

/// Die Wirkungen nach außen, gebündelt.
#[derive(Clone)]
pub struct WtEffects {
    pub desktop: Arc<dyn Desktop>,
    pub procs: Arc<dyn Processes>,
    pub console: Arc<dyn ConsoleInput>,
    pub launcher: Arc<dyn Launcher>,
}

/// Programme und Pfade für das Öffnen eines Agenten.
#[derive(Debug, Clone)]
pub struct WtSetup {
    pub hosts_file: PathBuf,
    pub state_dir: PathBuf,
    pub script: PathBuf,
    pub wt_exe: String,
    pub shell: String,
    /// Verstecktes Profil „Agent Deck“, falls in den WT-Einstellungen vorhanden.
    pub profile: Option<String>,
    /// Agenten in WSL: statt PowerShell steht `deck-wsl.exe` im Fenster.
    pub wsl: Option<WslLaunch>,
    /// WSL als zweite Umgebung, wenn die Agenten sonst unter Windows laufen.
    pub other_wsl: Option<WslLaunch>,
    /// Agenten auf einem Server; wechselt im laufenden Deck (`WtHost::set_remote`).
    pub remote: Option<RemoteLaunch>,
}

impl WtSetup {
    /// Wo neue Agenten starten.
    pub fn default_env(&self) -> Env {
        if self.wsl.is_some() { Env::Wsl } else { Env::Windows }
    }

    /// Der Start in WSL für `env`; `None` = PowerShell.
    pub fn wsl_for(&self, env: Env) -> Option<&WslLaunch> {
        self.wsl.as_ref().or(self.other_wsl.as_ref()).filter(|_| env == Env::Wsl)
    }
}

/// Was ein Fenster für einen Agenten in WSL braucht.
#[derive(Debug, Clone)]
pub struct WslLaunch {
    pub wsl: Wsl,
    /// `deck-wsl.exe` neben der App.
    pub launcher: String,
    /// `wt_agent.sh` im App-Ordner, als Linux-Pfad (`/mnt/c/…`).
    pub script: String,
    /// Startordner des Fensters für Windows Terminal (`-d`): ein Windows-Ordner, den es
    /// sicher gibt; in welchem Linux-Ordner der Agent arbeitet, sagt `wsl.exe --cd`.
    pub window_dir: String,
}

/// Was ein Fenster für einen Agenten auf einem Server braucht.
#[derive(Debug, Clone)]
pub struct RemoteLaunch {
    pub remote: Remote,
    pub hub: Hub,
    /// `deck-remote.exe` neben der App.
    pub launcher: String,
    pub window_dir: String,
    /// Claudes Einstellungen auf dem Laptop: Modus, Effort und Sprache reisen mit.
    pub claude_settings: PathBuf,
}

impl RemoteLaunch {
    /// Das Programm im Fenster samt Startangaben. Belegt zugleich die Sitzung für `slot`
    /// ([`Hub::open`]); `reattach` = Slot vor einem Neustart des Laptops.
    pub fn command(&self, slot: &str, state_dir: &str, folder: &str, argv: &[String], account: Option<&str>, reattach: Option<&str>) -> Result<Vec<String>, String> {
        let stamp = self.hub.stamp()?;
        let sid = argv.iter().position(|a| a == "--resume").and_then(|i| argv.get(i + 1));
        let name = self.hub.open(slot, sid.map(String::as_str), reattach);
        let own = server_slot(&name).to_string();
        let cwd = self.remote.to_linux(folder).unwrap_or_else(|| self.remote.repos_root.clone());
        let values = read_values(&self.claude_settings);
        let place = cwd.rsplit('/').find(|p| !p.is_empty()).unwrap_or("Agent");
        // Ohne E-Mail: die Angaben stehen auf dem Server in der Prozessliste.
        // Kennt die Verbindung die Konten noch nicht, ergänzt der Server den Rest zur Id.
        let of = |id: &str| self.hub.accounts().into_iter().find(|a| a.id == id).unwrap_or_else(|| ServerAccount { id: id.into(), ..Default::default() });
        let account = account.map(|id| ServerAccount { mail: None, ..of(id) });
        let server = ServerSpec {
            account,
            renew: self.hub.renewal(&name),
            name,
            slot: own.clone(),
            remote_control: if self.remote.remote_control { format!("{place} {own}") } else { String::new() },
            cwd,
            args: argv.to_vec(),
            settings: carried_settings(&values),
            rule: Path::new(state_dir).with_file_name(STANDBY_RULE_FILE).exists(),
            english: Lang::normalize(values.language.as_ref()).is_english(),
        };
        let spec = WindowSpec { slot: slot.into(), state: state_dir.into(), host: self.remote.host.to_string(), stamp, server };
        Ok(vec![self.launcher.clone(), encode(&spec)])
    }
}

/// Programm auf dem PATH als Text, sonst die Vorgabe (wie `shutil.which(...) or ...`).
fn which_or(name: &str, fallback: &str) -> String {
    which(name).map_or_else(|| fallback.to_string(), |p| p.to_string_lossy().into_owned())
}

/// Die echte Einrichtung: `wt.exe`, PowerShell 7 (sonst Windows PowerShell) und das
/// Profil „Agent Deck“, wenn es in den Einstellungen von Windows Terminal steht.
/// `envs` = die eingestellte Umgebung und die zweite daneben.
pub fn real_setup(app_dir: &Path, state_dir: &Path, script: PathBuf, envs: (&AgentEnv, Option<&AgentEnv>), wsl_files: (&Path, &Path)) -> WtSetup {
    let local = deck_core::paths::local_app_data();
    let wt_settings = local.join("Packages").join("Microsoft.WindowsTerminal_8wekyb3d8bbwe").join("LocalState").join("settings.json");
    // Das Profil steht entweder in der settings.json (Besitzer) oder kommt als Fragment vom
    // Installer (deck-setup wt-profile); Windows Terminal führt beide zusammen.
    let in_settings = fs::read_to_string(wt_settings).ok().is_some_and(|t| t.contains(&format!("\"{}\"", wt::PROFILE)));
    let profile = (in_settings || deck_services::wt_fragment::fragment_path().exists()).then(|| wt::PROFILE.to_string());
    WtSetup {
        hosts_file: app_dir.join(WT_HOSTS_FILE),
        state_dir: state_dir.to_path_buf(),
        script,
        wt_exe: which_or("wt.exe", "wt.exe"),
        shell: which_or("pwsh.exe", "powershell.exe"),
        profile,
        wsl: wsl_launch(envs.0, wsl_files.0, wsl_files.1),
        other_wsl: envs.1.and_then(|e| wsl_launch(e, wsl_files.0, wsl_files.1)),
        remote: None,
    }
}

/// `launcher` = `deck-wsl.exe`, `script` = `wt_agent.sh` (Windows-Pfade). `None` bei
/// Windows-Agenten oder wenn das Skript von WSL aus nicht erreichbar ist.
pub fn wsl_launch(env: &AgentEnv, launcher: &Path, script: &Path) -> Option<WslLaunch> {
    let w = env.wsl()?;
    Some(WslLaunch {
        wsl: w.clone(),
        launcher: launcher.to_string_lossy().into_owned(),
        script: w.to_linux(&script.to_string_lossy())?,
        window_dir: deck_core::paths::home_dir().to_string_lossy().into_owned(),
    })
}
