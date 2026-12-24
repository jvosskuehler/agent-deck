//! Alt+V in einem Fenster des Servers: das Bild aus der Zwischenablage des Laptops kommt zu
//! Claude auf dem Server. Dort könnte Claude die Zwischenablage nicht lesen. Liegt kein Bild
//! darin, geht die Taste unberührt weiter.

use std::collections::BTreeSet;
use std::sync::{Arc, RwLock};

use deck_core::wt::WINDOW_CLASS;
use deck_win::clipboard::{self, ClipPicture};
use tauri::AppHandle;

use crate::applog::note;
use crate::state::{lock, shared};
use crate::wt_host::{HostMap, WtHost};

/// Wie in Claude Code unter Windows.
const COMBO: &str = "alt+v";

/// Slots, deren Agent auf dem Server läuft. Der Tastatur-Haken darf nicht auf die Sperre
/// des Decks warten.
pub type ServerSlots = Arc<RwLock<BTreeSet<String>>>;

pub fn start(app: &AppHandle, hosts: HostMap) {
    let slots = lock(&shared(app).deck).remote.windows.clone();
    let wanted = move |fg: Option<deck_win::Hwnd>| {
        fg.filter(|&h| deck_win::window::class_of(h) == WINDOW_CLASS)
            .and_then(|h| WtHost::slot_of_title(&hosts, &deck_win::window::title_of(h)))
            .is_some_and(|s| slots.read().is_ok_and(|r| r.contains(&s)))
            && clipboard::has_picture()
    };
    crate::hotkey::listen_where(app, COMBO.into(), "Bild-Taste (Server)", wanted, paste);
}

fn paste(app: &AppHandle) {
    let (slot, hub) = {
        let state = shared(app);
        let deck = lock(&state.deck);
        (deck.wt.slot_in_front(), deck.remote.hub.clone())
    };
    let (Some(slot), Some(hub)) = (slot, hub) else { return };
    match png().and_then(|p| hub.paste_picture(&slot, &p).map(|()| p.len())) {
        Ok(n) => note(format!("Bild an {slot} auf dem Server ({} KB)", n / 1024)),
        Err(e) => {
            note(format!("Bild an {slot} auf dem Server: {e}"));
            deck_win::clipboard::beep();
        }
    }
}

fn png() -> Result<Vec<u8>, String> {
    match clipboard::picture() {
        Some(ClipPicture::Png(p)) => Ok(p),
        Some(ClipPicture::Dib(d)) => deck_core::dib::picture(&d).and_then(|p| encode(&p)).ok_or_else(|| "REMOTE_PICTURE_FORMAT".into()),
        None => Err("REMOTE_PICTURE_UNREADABLE".into()),
    }
}

fn encode(p: &deck_core::dib::Picture) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, p.width, p.height);
    e.set_color(png::ColorType::Rgb);
    e.set_depth(png::BitDepth::Eight);
    e.write_header().ok()?.write_image_data(&p.rgb).ok()?;
    Some(out)
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_screenshot_becomes_a_png() {
        let png = super::encode(&deck_core::dib::Picture { width: 1, height: 1, rgb: vec![1, 2, 3] }).unwrap();
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
    }
}
