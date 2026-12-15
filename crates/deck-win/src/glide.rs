//! Eigene Fenster gemeinsam verschieben, ein Bild je Schritt (Panel und sein Schattenbild
//! beim Ein- und Ausklappen), und die Windows-Einstellung „Animationen anzeigen“.
//!
//! Gemeinsam heißt: ein `DeferWindowPos`-Zug. Zwei einzelne `SetWindowPos` landen nicht
//! sicher im selben DWM-Bild, dann hinkt der Schatten dem Panel um ein Bild nach.

use windows::Win32::Foundation::HWND;
use windows::core::BOOL;
use windows::Win32::UI::WindowsAndMessaging::{
    BeginDeferWindowPos, DeferWindowPos, EndDeferWindowPos, HWND_TOPMOST, SPI_GETCLIENTAREAANIMATION,
    SWP_NOACTIVATE, SWP_NOOWNERZORDER, SWP_NOSIZE, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
};

use crate::guard;
use crate::types::{Error, Hwnd, Result};

/// Ein Fenster und wohin seine linke obere Ecke soll; `above`: direkt unter diesem Fenster
/// einordnen, `None` ganz oben unter den Fenstern „immer im Vordergrund“.
#[derive(Debug, Clone, Copy)]
pub struct Glide {
    pub hwnd: Hwnd,
    pub above: Option<Hwnd>,
    pub x: i32,
    pub y: i32,
}

/// Alle in einem Zug verschieben (Größe bleibt), ohne zu aktivieren.
pub fn move_together(moves: &[Glide]) -> Result<()> {
    guard::check("glide")?;
    let flags = SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
    // SAFETY: nur eigene Fenster; scheitert ein Schritt, gibt EndDeferWindowPos nichts frei,
    // was nicht DeferWindowPos selbst schon verworfen hätte.
    unsafe {
        let mut pos = BeginDeferWindowPos(moves.len() as i32).map_err(|e| Error::win("BeginDeferWindowPos", e))?;
        for m in moves {
            let after: HWND = m.above.map_or(HWND_TOPMOST, |h| h.h());
            pos = DeferWindowPos(pos, m.hwnd.h(), Some(after), m.x, m.y, 0, 0, flags).map_err(|e| Error::win("DeferWindowPos", e))?;
        }
        EndDeferWindowPos(pos).map_err(|e| Error::win("EndDeferWindowPos", e))
    }
}

/// Hat der Nutzer „Animationen anzeigen“ in Windows an? Im Zweifel ja.
pub fn animations_enabled() -> bool {
    let mut on = BOOL(1);
    // SAFETY: reine Abfrage in eine lokale Variable.
    let ok = unsafe {
        SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some((&raw mut on).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0))
    };
    ok.is_err() || on.as_bool()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moving_windows_is_blocked_in_tests() {
        assert!(move_together(&[Glide { hwnd: Hwnd(0), above: None, x: 0, y: 0 }]).is_err());
    }
}
