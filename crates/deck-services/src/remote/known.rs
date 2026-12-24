//! `~/.ssh/config` samt eingebundenen Dateien lesen (`deck_core::remote::ssh_config`).

use std::path::{Path, PathBuf};

use deck_core::remote::ssh_config::{KnownServer, includes, servers};

/// Die Dateien hinter einem `Include`; ein `*` gibt es nur im Dateinamen.
fn included(dir: &Path, pattern: &str) -> Vec<PathBuf> {
    let path = match pattern.strip_prefix("~/").or_else(|| pattern.strip_prefix("~\\")) {
        Some(rest) => dir.parent().unwrap_or(dir).join(rest),
        None => dir.join(pattern),
    };
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let Some((before, after)) = name.split_once('*') else { return vec![path] };
    let mut found: Vec<PathBuf> = path
        .parent()
        .and_then(|p| std::fs::read_dir(p).ok())
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            n.len() >= before.len() + after.len() && n.starts_with(before) && n.ends_with(after)
        })
        .map(|e| e.path())
        .collect();
    found.sort();
    found
}

/// `dir` = der Ordner `.ssh`. Fehlt etwas oder ist es unlesbar, gibt es dazu keine Vorschläge.
pub fn known_servers(dir: &Path) -> Vec<KnownServer> {
    let read = |p: &Path| std::fs::read(p).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    let main = read(&dir.join("config"));
    let mut text = main.clone();
    for file in includes(&main).iter().flat_map(|p| included(dir, p)) {
        text.push('\n');
        text += &read(&file);
    }
    servers(&text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn included_files_count_and_a_missing_folder_gives_no_suggestions() {
        let d = tempfile::tempdir().unwrap();
        let ssh = d.path().join(".ssh");
        assert_eq!(known_servers(&ssh), []);
        std::fs::create_dir_all(ssh.join("config.d")).unwrap();
        std::fs::write(ssh.join("config"), "Include config.d/*.conf ~/more\nHost a\n  User dev\n").unwrap();
        std::fs::write(ssh.join("config.d/x.conf"), "Host b\n").unwrap();
        std::fs::write(ssh.join("config.d/x.bak"), "Host alt\n").unwrap();
        std::fs::write(d.path().join("more"), "Host c\n").unwrap();
        let names: Vec<String> = known_servers(&ssh).into_iter().map(|s| s.host).collect();
        assert_eq!(names, ["a", "b", "c"]);
    }
}
