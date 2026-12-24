//! `deck-server paste <name>`: ein Bild aus der Zwischenablage des Laptops. Es kommt über
//! stdin; Claude bekommt seinen Pfad eingefügt und macht daraus ein Bild.

use std::io::Read;
use std::time::{SystemTime, UNIX_EPOCH};

use deck_core::paths::atomic_write;
use deck_core::remote::slots::valid_name;

use super::Dirs;
use super::tmux::Tmux;

const MAX: u64 = 64 * 1024 * 1024;
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";

pub fn paste(dirs: &Dirs, name: &str, input: impl Read) -> i32 {
    let mut png = Vec::new();
    if !valid_name(name) || input.take(MAX).read_to_end(&mut png).is_err() || !png.starts_with(PNG) {
        return 2;
    }
    let tmux = Tmux::new(dirs);
    if !tmux.has(name) {
        return 1;
    }
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis());
    // Im Ordner der Sitzung: mit ihr verschwindet auch das Bild.
    let file = dirs.session(name).join("pictures").join(format!("{now}.png"));
    let saved = std::fs::create_dir_all(file.parent().unwrap_or(&file)).and_then(|()| atomic_write(&file, &png));
    if let Err(e) = saved {
        eprintln!("Agent Deck: REMOTE_PICTURE_FAILED: {:?}", e.kind());
        return 1;
    }
    if tmux.paste(name, &file.to_string_lossy()) { 0 } else { 1 }
}
