//! Was im Ordner eines weiteren Claude-Kontos geteilt ist und was ihm allein gehört. Gilt
//! auf dem Laptop (`deck_services::account_dirs`) wie auf einem Server
//! (`deck_hooks::server::accounts`).

use std::io;
use std::path::Path;

use serde_json::{Map, Value};

use crate::paths::{load_json, save_json};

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
const ONBOARDED: &str = "hasCompletedOnboarding";
const TRUSTED: &str = "hasTrustDialogAccepted";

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

/// Trägt in `own` das Vertrauen in den Ordner `cwd` und die erledigte Einrichtung nach, wenn
/// eines der Konten in `others` sie schon hat: sonst hielte Claude Code nach einem Kontowechsel
/// mit einer Rückfrage an. `true` = geschrieben.
pub fn carry_over(own: &Path, others: &[&Path], cwd: &str) -> io::Result<bool> {
    let mut data = match load_json(own) {
        Some(Value::Object(m)) => m,
        None if std::fs::symlink_metadata(own).is_err() => Map::new(),
        _ => return Err(io::Error::new(io::ErrorKind::InvalidData, "claude.json")),
    };
    let others: Vec<Value> = others.iter().filter(|p| **p != own).filter_map(|p| load_json(p)).collect();
    let yes = |v: Option<&Value>| v.and_then(Value::as_bool) == Some(true);
    let mut changed = false;
    if !yes(data.get(ONBOARDED)) && others.iter().any(|o| yes(o.get(ONBOARDED))) {
        data.insert(ONBOARDED.into(), true.into());
        changed = true;
    }
    // Claude Code schreibt den Ordner auch unter Windows mit „/“.
    let folder = if cfg!(windows) { cwd.replace('\\', "/") } else { cwd.to_string() };
    let trusts = |projects: Option<&Value>| yes(projects.and_then(|p| p.get(&folder)).and_then(|p| p.get(TRUSTED)));
    if !trusts(data.get("projects")) && others.iter().any(|o| trusts(o.get("projects"))) {
        let projects = data.entry("projects").or_insert_with(|| Value::Object(Map::new()));
        let entry = projects.as_object_mut().map(|p| p.entry(folder).or_insert_with(|| Value::Object(Map::new())));
        if let Some(e) = entry.and_then(Value::as_object_mut) {
            e.insert(TRUSTED.into(), true.into());
            changed = true;
        }
    }
    if changed {
        save_json(own, &Value::Object(data))?;
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn file(dir: &Path, name: &str, v: Value) -> std::path::PathBuf {
        let p = dir.join(name);
        save_json(&p, &v).unwrap();
        p
    }

    #[test]
    fn a_folder_trusted_under_one_account_is_trusted_under_the_next() {
        let d = tempfile::tempdir().unwrap();
        let own = file(d.path(), "own", json!({"oauthAccount": {"accountUuid": "a"}, "projects": {"/r": {"allowedTools": ["x"]}}}));
        let other = file(d.path(), "other", json!({"hasCompletedOnboarding": true, "oauthAccount": {"accountUuid": "b"}, "projects": {"/r": {"hasTrustDialogAccepted": true}, "/fremd": {"hasTrustDialogAccepted": true}}}));
        assert!(carry_over(&own, &[&own, &other], "/r").unwrap());
        assert_eq!(load_json(&own).unwrap(), json!({"hasCompletedOnboarding": true, "oauthAccount": {"accountUuid": "a"}, "projects": {"/r": {"allowedTools": ["x"], "hasTrustDialogAccepted": true}}}));
        assert!(!carry_over(&own, &[&own, &other], "/r").unwrap(), "beim zweiten Mal bleibt die Datei unberührt");
    }

    #[test]
    fn a_folder_nobody_trusts_stays_untrusted_and_a_broken_file_stays_as_it_is() {
        let d = tempfile::tempdir().unwrap();
        let own = file(d.path(), "own", json!({"hasCompletedOnboarding": true}));
        let other = file(d.path(), "other", json!({"projects": {"/r": {"hasTrustDialogAccepted": false}}}));
        assert!(!carry_over(&own, &[&other], "/r").unwrap());
        std::fs::write(&own, "{kaputt").unwrap();
        assert!(carry_over(&own, &[&other], "/r").is_err());
        assert_eq!(std::fs::read_to_string(&own).unwrap(), "{kaputt");
    }
}
