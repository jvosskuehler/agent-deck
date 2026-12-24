//! Wo die App ihre Dateien findet, und was beim Start einmal eingerichtet wird.
//!
//! Alles hängt an einem [`Paths`]-Wert, den `lib.rs` ganz oben aus den Vorgaben baut.
//! Tests reichen einen Wegwerf-Ordner herein und erreichen so nie die echten Dateien.

use std::fs;
use std::path::{Path, PathBuf};

use deck_core::paths;

use crate::applog::note;

/// Startskript der Windows-Terminal-Agenten (aus `deck/ops/wt_agent.ps1`). Fest in die
/// App eingebaut und beim Start in den App-Ordner geschrieben: so liegt es im
/// Entwicklungsbuild wie in der installierten App an derselben Stelle, ohne
/// Ressourcen-Konfiguration.
pub const WT_AGENT_SCRIPT: &str = include_str!("../../../resources/wt_agent.ps1");
pub const WT_AGENT_FILE: &str = "wt_agent.ps1";
/// Skript des Anmeldefensters eines Kontos (`WtHost::launch_login`), ebenso eingebaut.
pub const WT_LOGIN_SCRIPT: &str = include_str!("../../../resources/wt_login.ps1");
pub const WT_LOGIN_FILE: &str = "wt_login.ps1";
/// Dasselbe für Agenten in WSL (`deck-wsl.exe` startet es in der Distro über `/mnt/c/…`).
pub const WT_AGENT_SH: &str = include_str!("../../../resources/wt_agent.sh");
pub const WT_AGENT_SH_FILE: &str = "wt_agent.sh";
/// Claude-Code-Mod „arbeiter-zeile“: Arbeiter und Subagents eines Chats unter der Eingabe.
/// `wt_agent.ps1` nennt den Ordner in `CLAUDE_CODE_PLUGIN_DIRS`.
pub const MOD_DIR: &str = "mod/arbeiter-zeile";
const MOD_FILES: [(&str, &str); 5] = [
    ("types/index.d.ts", include_str!("../../../resources/mod/arbeiter-zeile/types/index.d.ts")),
    ("hooks/lines.ts", include_str!("../../../resources/mod/arbeiter-zeile/hooks/lines.ts")),
    ("hooks/register.tsx", include_str!("../../../resources/mod/arbeiter-zeile/hooks/register.tsx")),
    ("hooks/hooks.json", include_str!("../../../resources/mod/arbeiter-zeile/hooks/hooks.json")),
    // Zuletzt: erst mit dem Manifest gilt der Ordner als Mod.
    (".claude-plugin/plugin.json", include_str!("../../../resources/mod/arbeiter-zeile/.claude-plugin/plugin.json")),
];
/// Taskleisten-Symbol der Terminal-Agenten (`tools/make_icons.py`), ebenso eingebaut.
/// Windows liest es aus einer Datei, darum muss es auf der Platte liegen.
pub const AGENT_ICON: &[u8] = include_bytes!("../../../resources/agent-taskbar.ico");
pub const AGENT_ICON_FILE: &str = "agent-taskbar.ico";

#[derive(Debug, Clone)]
pub struct Paths {
    /// `%LOCALAPPDATA%\claude-agent-deck`: Laufzeitdateien (bindings.json …).
    pub app_dir: PathBuf,
    /// `…\state`: hier schreiben die Hooks.
    pub state_dir: PathBuf,
    /// `~/.claude/settings.json`.
    pub claude_settings: PathBuf,
    /// `~/.claude/projects`: Transcripts.
    pub projects_dir: PathBuf,
    /// Ordner der laufenden Exe; daneben liegen deck-console, deck-report …
    pub exe_dir: PathBuf,
    /// `.claude.json` des Hauptkontos (`~/.claude.json`, mit `CLAUDE_CONFIG_DIR` darin):
    /// Vorlage für ein neues Konto und Quelle der E-Mail.
    pub claude_json: PathBuf,
}

impl Paths {
    pub fn from_env() -> Paths {
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| PathBuf::from("."));
        Paths {
            app_dir: paths::app_dir(),
            state_dir: paths::state_dir(),
            claude_settings: deck_core::claude::settings::settings_path(),
            projects_dir: deck_core::claude::summary_cache::projects_dir(),
            exe_dir,
            claude_json: deck_services::usage::account::cli_account_path(),
        }
    }

    /// Für Tests: alles unter einem Ordner.
    #[cfg(test)]
    pub fn under(root: &Path) -> Paths {
        Paths {
            app_dir: root.to_path_buf(),
            state_dir: root.join("state"),
            claude_settings: root.join("claude").join("settings.json"),
            projects_dir: root.join("claude").join("projects"),
            exe_dir: root.join("bin"),
            claude_json: root.join("claude.json"),
        }
    }

    pub fn wt_agent_script(&self) -> PathBuf {
        self.app_dir.join(WT_AGENT_FILE)
    }

    /// `deck-wsl.exe` neben der App (Starter der Agenten in WSL).
    pub fn wsl_launcher(&self) -> PathBuf {
        self.exe_dir.join("deck-wsl.exe")
    }

    /// `deck-remote.exe` neben der App (Starter der Agenten auf einem Server).
    pub fn remote_launcher(&self) -> PathBuf {
        self.exe_dir.join("deck-remote.exe")
    }

    pub fn wt_agent_sh(&self) -> PathBuf {
        self.app_dir.join(WT_AGENT_SH_FILE)
    }

    /// Agenten in WSL: Claudes Einstellungen und Transcripts liegen in der Distro.
    pub fn with_claude_dir(mut self, dir: Option<PathBuf>) -> Paths {
        if let Some(d) = dir {
            self.claude_settings = d.join("settings.json");
            self.projects_dir = d.join("projects");
        }
        self
    }

    pub fn wt_login_script(&self) -> PathBuf {
        self.app_dir.join(WT_LOGIN_FILE)
    }

    /// Claudes Konfigurationsordner des Hauptkontos (darin liegt `settings.json`).
    pub fn claude_dir(&self) -> PathBuf {
        self.claude_settings.parent().map_or_else(|| PathBuf::from("."), Path::to_path_buf)
    }

    pub fn agent_icon(&self) -> PathBuf {
        self.app_dir.join(AGENT_ICON_FILE)
    }
}

/// Einmal je Start: Zustandsordner anlegen und die eingebauten Dateien (Startskript der
/// Terminal-Agenten, Taskleisten-Symbol) ablegen. Geschrieben wird nur, was abweicht:
/// so ersetzt ein Update eine alte Fassung, ohne bei jedem Start die Platte anzufassen.
pub fn prepare(p: &Paths) {
    let _ = fs::create_dir_all(&p.state_dir);
    // Das Shell-Skript immer mit LF: ein CR am Zeilenende verstünde bash als Teil des Befehls.
    let sh = WT_AGENT_SH.replace('\r', "");
    let mod_dir = p.app_dir.join(MOD_DIR);
    let mods = MOD_FILES.map(|(name, text)| (mod_dir.join(name), text.as_bytes()));
    let built_in: [(PathBuf, &[u8]); 4] = [
        (p.wt_agent_script(), WT_AGENT_SCRIPT.as_bytes()),
        (p.wt_login_script(), WT_LOGIN_SCRIPT.as_bytes()),
        (p.wt_agent_sh(), sh.as_bytes()),
        (p.agent_icon(), AGENT_ICON),
    ];
    for (path, bytes) in built_in.into_iter().chain(mods) {
        if let Some(dir) = path.parent() {
            let _ = fs::create_dir_all(dir);
        }
        if fs::read(&path).ok().as_deref() != Some(bytes)
            && let Err(e) = paths::atomic_write(&path, bytes)
        {
            note(format!("{} nicht schreibbar: {e}", path.display()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_built_in_files_land_in_the_app_folder_and_a_stale_copy_is_replaced() {
        let tmp = tempfile::tempdir().unwrap();
        let p = Paths::under(&tmp.path().join("app"));
        fs::create_dir_all(&p.app_dir).unwrap();
        fs::write(p.wt_agent_script(), "alt").unwrap();

        prepare(&p);
        assert!(p.state_dir.is_dir());
        assert_eq!(fs::read_to_string(p.wt_agent_script()).unwrap(), WT_AGENT_SCRIPT);
        assert_eq!(fs::read_to_string(p.wt_login_script()).unwrap(), WT_LOGIN_SCRIPT);
        assert_eq!(fs::read(p.agent_icon()).unwrap(), AGENT_ICON);
        for (name, text) in MOD_FILES {
            assert_eq!(fs::read_to_string(p.app_dir.join(MOD_DIR).join(name)).unwrap(), text);
        }
        assert!(WT_AGENT_SCRIPT.contains(&MOD_DIR.replace('/', "\\")), "das Startskript nennt denselben Ordner");
        assert!(!fs::read(p.wt_agent_sh()).unwrap().contains(&b'\r'), "Shell-Skript mit LF");
    }
}
