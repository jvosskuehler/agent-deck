//! Ordner, in denen das Menü der ＋-Karte eine Session startet: angeheftete Ordner
//! (`deck_settings.json` [`PINNED_FOLDERS`]) und die Repos unter dem Repos-Ordner.
//!
//! Ordner stehen als Windows-Pfade da (in WSL `\\wsl.localhost\…`), wie die Ordner der
//! Blöcke in `wt_hosts.json`: so vergleicht das Deck sie ohne Umrechnung.

use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

/// Schlüssel in `deck_settings.json`: Liste angehefteter Ordner, in der Reihenfolge des
/// Anheftens.
pub const PINNED_FOLDERS: &str = "pinned_folders";

/// Angeheftete Ordner. Tolerant: alles außer nichtleerem Text fällt weg.
pub fn pinned(settings: &Map<String, Value>) -> Vec<String> {
    let Some(Value::Array(items)) = settings.get(PINNED_FOLDERS) else { return Vec::new() };
    items.iter().filter_map(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect()
}

/// Ordner anheften. `false` = war schon da oder leer (nichts zu speichern).
pub fn pin(settings: &mut Map<String, Value>, folder: &str) -> bool {
    let folder = folder.trim();
    let mut list = pinned(settings);
    if folder.is_empty() || list.iter().any(|p| same_folder(p, folder)) {
        return false;
    }
    list.push(folder.to_string());
    settings.insert(PINNED_FOLDERS.into(), list.into());
    true
}

/// Ordner lösen. `false` = war nicht angeheftet. Die letzte Nadel nimmt den Schlüssel mit.
pub fn unpin(settings: &mut Map<String, Value>, folder: &str) -> bool {
    let list = pinned(settings);
    let keep: Vec<String> = list.iter().filter(|p| !same_folder(p, folder)).cloned().collect();
    if keep.len() == list.len() {
        return false;
    }
    if keep.is_empty() {
        settings.remove(PINNED_FOLDERS);
    } else {
        settings.insert(PINNED_FOLDERS.into(), keep.into());
    }
    true
}

/// Derselbe Ordner? Ohne Groß/klein, Trennerart und Schluss-Trenner (Windows-Pfade).
pub fn same_folder(a: &str, b: &str) -> bool {
    norm(a) == norm(b)
}

/// Ordnerpfad zum Vergleichen: Trenner vereinheitlicht, ohne Schluss-Trenner, klein.
pub fn norm(p: &str) -> String {
    p.trim().replace('/', "\\").trim_end_matches('\\').to_lowercase()
}

/// Name eines Ordners für Menü und Blockkopf: sein letzter Teil, unter Windows wie Linux.
pub fn folder_name(p: &str) -> String {
    p.trim().trim_end_matches(['\\', '/']).rsplit(['\\', '/']).next().unwrap_or_default().to_string()
}

/// Die Repos direkt unter `root`: Unterordner mit `.git` (Ordner oder Datei, ein worktree
/// hat eine Datei), nach Namen sortiert ohne Groß/klein. Fehlt `root`: leer.
pub fn repos_in(root: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(root) else { return Vec::new() };
    let mut repos: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| p.is_dir() && p.join(".git").exists()).collect();
    repos.sort_by_key(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()));
    repos
}
