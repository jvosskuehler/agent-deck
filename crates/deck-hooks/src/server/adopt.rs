//! `deck-server adopt`: Regeln und Erinnerungen, die das Deck nach `incoming/` kopiert hat,
//! an ihren Platz unter `$HOME` legen. Was dort schon anders steht, bleibt daneben als
//! `<Datei>.before-agent-deck` erhalten.

use std::fs;
use std::path::{Path, PathBuf};

use super::Dirs;

pub const SAVED: &str = "before-agent-deck";

fn files_under(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        // Nichts aus Verknüpfungen: sie könnten aus dem Ordner herausführen.
        match e.file_type() {
            Ok(t) if t.is_dir() => files_under(&e.path(), out),
            Ok(t) if t.is_file() => out.push(e.path()),
            _ => {}
        }
    }
}

/// (übernommen, davon Vorhandenes gesichert)
pub fn adopt(dirs: &Dirs) -> std::io::Result<(usize, usize)> {
    let from = dirs.base().join("incoming");
    let mut files = Vec::new();
    files_under(&from, &mut files);
    let (mut taken, mut saved) = (0, 0);
    for f in files {
        let Ok(rel) = f.strip_prefix(&from) else { continue };
        let dst = dirs.home.join(rel);
        let bytes = fs::read(&f)?;
        match fs::read(&dst) {
            Ok(old) if old == bytes => continue,
            Ok(_) => {
                let keep = PathBuf::from(format!("{}.{SAVED}", dst.display()));
                // Nur das erste Mal: danach stünde dort unsere eigene Fassung von gestern.
                if !keep.exists() {
                    fs::rename(&dst, keep)?;
                    saved += 1;
                }
            }
            Err(_) => {}
        }
        dst.parent().map_or(Ok(()), fs::create_dir_all)?;
        deck_core::paths::atomic_write(&dst, &bytes)?;
        taken += 1;
    }
    fs::remove_dir_all(&from).or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) })?;
    Ok((taken, saved))
}
