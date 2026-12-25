//! Was im Ordner eines weiteren Claude-Kontos geteilt ist und was ihm allein gehört. Gilt
//! auf dem Laptop (`deck_services::account_dirs`) wie auf einem Server
//! (`deck_hooks::server::accounts`).

use std::path::Path;

use serde_json::{Map, Value};

/// Ordner, die ein weiteres Konto mit dem Hauptkonto teilt.
pub const LINK_DIRS: [&str; 20] = [
    "projects", "hooks", "scripts", "skills", "plugins", "themes", "file-history", "sessions", "session-env", "shell-snapshots",
    "paste-cache", "ide", "jobs", "downloads", "backups", "agents", "commands", "rules", "todos", "output-styles",
];
/// Dateien, die es teilt.
pub const LINK_FILES: [&str; 4] = ["settings.json", "keybindings.json", "history.jsonl", "agent-deck-wt.settings.json"];
/// Wird nicht verknüpft, sondern importiert: Claude Code lädt `~/.claude/CLAUDE.md` unter
/// `CLAUDE_CONFIG_DIR` nicht mehr und warnt, solange die Datei des Kontos sie nicht importiert.
pub const MEMORY_FILE: &str = "CLAUDE.md";
/// Liegt in jedem Ordner, den das Deck als Konto angelegt hat. Ohne sie entfernt das Deck
/// nichts: ein verschriebener Pfad in den Einstellungen soll keinen fremden Ordner leeren.
pub const MARKER: &str = ".agent-deck-account";
pub const CREDENTIALS: &str = ".credentials.json";
pub const CLAUDE_JSON: &str = ".claude.json";
pub const SIGNED_IN_AS: &str = "oauthAccount";

/// Die Importzeile auf die `CLAUDE.md` des Hauptkontos; liegt es am üblichen Ort, in der
/// Form, die Claude Code in seiner Warnung selbst vorschlägt.
pub fn memory_import(main: &Path, home: &Path) -> String {
    let target = if main == home.join(".claude") {
        format!("~/.claude/{MEMORY_FILE}")
    } else {
        main.join(MEMORY_FILE).to_string_lossy().replace('\\', "/")
    };
    format!("@{target}\n")
}

/// Eine `.claude.json` ohne die Anmeldung, zu der sie gehört.
pub fn without_sign_in(mut claude_json: Map<String, Value>) -> Map<String, Value> {
    claude_json.remove(SIGNED_IN_AS);
    claude_json
}
