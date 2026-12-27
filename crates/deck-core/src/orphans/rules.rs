//! Was nie beendet wird, und wie ein Prozess im Log heißt.
//!
//! WICHTIGER als das Finden ist das NICHT-Finden: aus einem Agentenfenster laufen auch
//! Claude selbst, der Konsolenwirt und manchmal das Deck. Die Sperrliste nennt zu jedem
//! Eintrag den Grund ([`Protected`]); die Tests halten sie fest.

/// Warum ein Prozess geschützt ist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Protected {
    /// Claude Code selbst (claude.exe oder node mit `@anthropic-ai/claude-code`).
    Claude,
    /// Ein Programm des Decks oder etwas aus seinem Programmordner.
    Deck,
    /// Docker Desktop, Engine, vpnkit, WSL-Dienst.
    Docker,
    /// Konsolenwirt (`conhost`, `OpenConsole`): endet mit seiner Konsole von selbst.
    Console,
    /// Windows Terminal und `wt.exe`.
    Terminal,
    /// Der Explorer (Start-Process ohne Fenster kann ihn als Eltern haben).
    Explorer,
    /// Windows-Kernprozesse.
    System,
    /// Sitzung 0: Dienste, dort startet kein Entwickler etwas.
    Session0,
}

/// Programme des Decks (Kleinschreibung, ohne `.exe`); `deck-watchdog` gab es bis
/// 24.11.2026 und kann auf alten Installationen noch laufen.
const DECK_EXES: [&str; 10] =
    ["agent-deck", "deck-console", "deck-report", "deck-statusline", "deck-watchdog", "deck-setup", "deck-wsl", "deck-remote", "deck-worker", "deck-chat"];
/// Programmordner des Decks unter `%LOCALAPPDATA%`.
const DECK_DIR: &str = "\\claude-agent-deck\\";
const CONSOLE_EXES: [&str; 2] = ["conhost", "openconsole"];
const TERMINAL_EXES: [&str; 3] = ["windowsterminal", "wt", "windowsterminalshellext"];
const SYSTEM_EXES: [&str; 16] = [
    "system", "idle", "smss", "csrss", "wininit", "winlogon", "services", "lsass", "lsaiso", "svchost", "spoolsv", "dwm",
    "fontdrvhost", "sihost", "ctfmon", "taskhostw",
];
const DOCKER_PREFIXES: [&str; 6] = ["docker", "com.docker.", "vpnkit", "wslservice", "wslhost", "wslrelay"];
/// Dateinamen, unter denen Claude Code startet (Exe, npm-Shim, Skript).
const CLAUDE_FILES: [&str; 5] = ["claude", "claude.exe", "claude.cmd", "claude.ps1", "claude.js"];

/// Ein Programm des Decks? Was darunter läuft (seine WebView), gehört zu keinem Agenten,
/// auch wenn das Deck aus einem Agentenfenster heraus gestartet wurde.
pub fn is_deck_exe(exe: &str) -> bool {
    DECK_EXES.contains(&exe_stem(exe).as_str())
}

/// Exe-Name ohne Pfad und ohne `.exe`, klein.
pub fn exe_stem(exe: &str) -> String {
    let name = file_name(exe).to_ascii_lowercase();
    name.strip_suffix(".exe").map(str::to_string).unwrap_or(name)
}

fn file_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

/// Ist dieser Prozess geschützt? `None` = darf angeboten und beendet werden.
pub fn protected(pid: u32, exe: &str, image: Option<&str>, cmdline: Option<&str>, session: Option<u32>) -> Option<Protected> {
    if pid <= 4 {
        return Some(Protected::System);
    }
    // Nur eine ECHTE 0 zählt: eine unbekannte Sitzung darf nicht alles schützen.
    if session == Some(0) {
        return Some(Protected::Session0);
    }
    let stem = exe_stem(exe);
    if is_claude(&stem, cmdline) {
        return Some(Protected::Claude);
    }
    let in_deck_dir = image.is_some_and(|i| i.to_ascii_lowercase().contains(DECK_DIR));
    if DECK_EXES.contains(&stem.as_str()) || in_deck_dir {
        return Some(Protected::Deck);
    }
    if DOCKER_PREFIXES.iter().any(|p| stem.starts_with(p)) || stem == "docker desktop" {
        return Some(Protected::Docker);
    }
    if CONSOLE_EXES.contains(&stem.as_str()) {
        return Some(Protected::Console);
    }
    if TERMINAL_EXES.contains(&stem.as_str()) {
        return Some(Protected::Terminal);
    }
    if stem == "explorer" {
        return Some(Protected::Explorer);
    }
    if SYSTEM_EXES.contains(&stem.as_str()) {
        return Some(Protected::System);
    }
    None
}

/// Claude Code am Namen, am Programm in den ersten beiden Argumenten (`node …\claude.js`,
/// npm-Shim) oder am npm-Paket. Bewusst NICHT an einem Ordner `claude` irgendwo im Pfad:
/// Claude legt Ausgabedateien unter `%TEMP%\claude\…` ab, und ein Hintergrundjob mit so
/// einem Pfad in der Kommandozeile ist ein Dev-Server, nicht Claude.
fn is_claude(stem: &str, cmdline: Option<&str>) -> bool {
    if stem == "claude" {
        return true;
    }
    let Some(cmd) = cmdline else { return false };
    let lower = cmd.to_ascii_lowercase();
    if lower.contains("@anthropic-ai/claude-code") || lower.contains("@anthropic-ai\\claude-code") {
        return true;
    }
    split_cmdline(cmd).iter().take(2).any(|a| CLAUDE_FILES.contains(&file_name(a).to_ascii_lowercase().as_str()))
}

/// Kommandozeile zerlegen wie `CommandLineToArgvW`, vereinfacht: Leerraum trennt, `"…"`
/// hält zusammen, `\"` ist ein Anführungszeichen. Für die Anzeige genügt das.
pub fn split_cmdline(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let (mut quoted, mut in_token) = (false, false);
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&'"') => {
                chars.next();
                cur.push('"');
                in_token = true;
            }
            '"' => {
                quoted = !quoted;
                in_token = true;
            }
            c if c.is_whitespace() && !quoted => {
                if in_token {
                    out.push(std::mem::take(&mut cur));
                    in_token = false;
                }
            }
            c => {
                cur.push(c);
                in_token = true;
            }
        }
    }
    if in_token {
        out.push(cur);
    }
    out
}
