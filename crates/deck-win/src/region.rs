//! Ein eigenes Fenster auf eine Form aus Zeilen zuschneiden (`SetWindowRgn`).
//!
//! Für das Panel: seine Webview ist deckend (nur so glättet sie Schrift mit ClearType),
//! die Form bekommt es über diesen Ausschnitt. Das treppt an runden Ecken; die geglätteten
//! Eckpixel zeigt das Bildfenster darunter ([`crate::shadow_window`]).

use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::{CombineRgn, CreateRectRgn, DeleteObject, RGN_OR, SetWindowRgn};

use crate::guard;
use crate::types::{Error, Hwnd, Result};

/// Gleiche Zeilen untereinander zu Rechtecken `(links, oben, rechts, unten)` zusammenfassen.
pub fn row_rects(rows: &[(i32, i32, i32)]) -> Vec<(i32, i32, i32, i32)> {
    let mut out: Vec<(i32, i32, i32, i32)> = Vec::new();
    for &(y, x0, x1) in rows {
        match out.last_mut() {
            Some(last) if last.3 == y && last.0 == x0 && last.2 == x1 => last.3 = y + 1,
            _ => out.push((x0, y, x1, y + 1)),
        }
    }
    out
}

/// Das Fenster zeigt nur noch die Zeilen `(y, x0, x1)` (Fensterkoordinaten). Ohne Zeilen
/// zeigt es nichts.
pub fn set_rows(hwnd: Hwnd, rows: &[(i32, i32, i32)]) -> Result<()> {
    guard::check("region")?;
    // SAFETY: Die Region gehört nach erfolgreichem SetWindowRgn dem System, sonst wird
    // sie hier freigegeben; die Teilregionen leben nur in der Schleife.
    unsafe {
        let rgn = CreateRectRgn(0, 0, 0, 0);
        for (l, t, r, b) in row_rects(rows) {
            let part = CreateRectRgn(l, t, r, b);
            CombineRgn(Some(rgn), Some(rgn), Some(part), RGN_OR);
            let _ = DeleteObject(part.into());
        }
        if SetWindowRgn(hwnd.h(), Some(rgn), true) == 0 {
            let _ = DeleteObject(rgn.into());
            return Err(Error::Helper("SetWindowRgn abgelehnt".into()));
        }
    }
    Ok(())
}

/// Bis zum nächsten Bild des Desktops warten: der Takt für eine eigene Animation.
pub fn wait_frame() {
    // SAFETY: wartet nur. Ohne Komposition kehrt der Aufruf sofort zurück, darum die Pause.
    if unsafe { DwmFlush() }.is_err() {
        std::thread::sleep(std::time::Duration::from_millis(8));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn equal_rows_merge_into_one_rectangle_and_a_gap_starts_a_new_one() {
        let rows = [(0, 1, 9), (1, 1, 9), (2, 2, 8), (4, 2, 8)];
        assert_eq!(row_rects(&rows), vec![(1, 0, 9, 2), (2, 2, 8, 3), (2, 4, 8, 5)]);
    }

    #[test]
    fn cutting_a_window_is_blocked_in_tests() {
        assert!(set_rows(Hwnd(0), &[]).is_err());
    }
}
