//! Eine Tastenkombination, die nur gilt, solange bestimmte Fenster vorn sind: ein
//! systemweiter Tastatur-Haken (`WH_KEYBOARD_LL`) auf eigenem Thread. Anders als
//! `RegisterHotKey` (`hotkey.rs`) nimmt er die Taste keinem anderen Programm weg: ist
//! kein passendes Fenster vorn, geht sie unberührt weiter (Strg+Shift+T bleibt im Browser).
//!
//! Windows nimmt den Haken still weg, wenn er zu langsam antwortet. `wanted` entscheidet
//! darum nur kurz anhand des Fensters vorn, und `on_press` sollte die eigentliche Arbeit
//! an einen anderen Thread geben.

use std::cell::RefCell;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, MOD_ALT, MOD_CONTROL, MOD_SHIFT, MOD_WIN, VK_CONTROL, VK_LMENU, VK_LWIN, VK_MENU, VK_RMENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetMessageW, KBDLLHOOKSTRUCT, MSG, SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_KEYDOWN, WM_SYSKEYDOWN,
};

use crate::guard;
use crate::hotkey::Combo;
use crate::types::{Error, Hwnd, Result};

/// Gehalten meldet sich Alt ständig neu. Bleibt das so lange aus, ging sein Loslassen verloren
/// (etwa am Sperrbildschirm).
const ALT_REPEAT_GAP: Duration = Duration::from_millis(1500);

type Handler = Box<dyn FnMut(u32, bool) -> bool>;

thread_local! {
    static HANDLER: RefCell<Option<Handler>> = const { RefCell::new(None) };
}

fn down(vk: u16) -> bool {
    // SAFETY: reine Abfrage; das oberste Bit heißt „gerade gedrückt“.
    unsafe { GetAsyncKeyState(i32::from(vk)) as u16 & 0x8000 != 0 }
}

/// Die gerade gedrückten Modifier als `MOD_*`-Bits.
fn modifiers() -> u32 {
    let mut m = 0;
    if down(VK_CONTROL.0) {
        m |= MOD_CONTROL.0;
    }
    if down(VK_SHIFT.0) {
        m |= MOD_SHIFT.0;
    }
    if down(VK_MENU.0) {
        m |= MOD_ALT.0;
    }
    if down(VK_LWIN.0) || down(VK_RWIN.0) {
        m |= MOD_WIN.0;
    }
    m
}

/// Alt, wie der Haken es selbst gesehen hat. PowerToys („Grab and Move“) hält das Drücken
/// zurück, bis die nächste Taste kommt: bei ihr weiß Windows noch nichts von Alt.
#[derive(Default)]
struct AltSeen(Option<Instant>);

impl AltSeen {
    fn note(&mut self, vk: u32, is_down: bool, now: Instant) {
        if [VK_MENU, VK_LMENU, VK_RMENU].iter().any(|k| u32::from(k.0) == vk) {
            self.0 = is_down.then_some(now);
        }
    }

    fn bits(&self, now: Instant) -> u32 {
        if self.0.is_some_and(|at| now.duration_since(at) < ALT_REPEAT_GAP) { MOD_ALT.0 } else { 0 }
    }
}

unsafe extern "system" fn hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        let is_down = matches!(wparam.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
        // SAFETY: bei code >= 0 zeigt lparam auf eine KBDLLHOOKSTRUCT, die Windows hält.
        let vk = unsafe { (*(lparam.0 as *const KBDLLHOOKSTRUCT)).vkCode };
        let swallow = HANDLER.with(|h| h.try_borrow_mut().ok().and_then(|mut h| h.as_mut().map(|f| f(vk, is_down))));
        if swallow == Some(true) {
            return LRESULT(1);
        }
    }
    // SAFETY: unverändert weiterreichen.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// Den Haken setzen und diesen Thread ihm überlassen; kehrt nur bei einem Fehler zurück.
/// Bei `combo` fragt er `wanted` mit dem Fenster vorn: `true` schluckt die Taste und ruft
/// `on_press`, sonst geht sie weiter. Wiederholungen beim Gedrückthalten zählen nicht.
pub fn run(combo: Combo, mut wanted: impl FnMut(Option<Hwnd>) -> bool + 'static, mut on_press: impl FnMut() + 'static) -> Result<()> {
    guard::check("key_hook")?;
    let mut held = false;
    let mut alt = AltSeen::default();
    HANDLER.with(|h| {
        *h.borrow_mut() = Some(Box::new(move |vk, is_down| {
            let now = Instant::now();
            alt.note(vk, is_down, now);
            if vk == combo.vk && !is_down {
                held = false;
                return false;
            }
            if !is_down || vk != combo.vk || modifiers() | alt.bits(now) != combo.modifiers {
                held = false;
                return false;
            }
            if !wanted(crate::focus::foreground_hwnd()) {
                return false;
            }
            if !std::mem::replace(&mut held, true) {
                on_press();
            }
            true
        }))
    });
    // SAFETY: `hook` ist eine echte extern-Funktion; ohne Modul und Thread gilt der Haken
    // systemweit und läuft in diesem Thread.
    let handle = unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook), None, 0) }.map_err(|e| Error::win("SetWindowsHookExW", e))?;
    let mut msg = MSG::default();
    // SAFETY: lokale MSG-Struktur; die Schleife hält den Haken am Leben.
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
        if guard::effects_forbidden() {
            break;
        }
    }
    // SAFETY: der eben gesetzte Haken.
    let _ = unsafe { UnhookWindowsHookEx(handle) };
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const V: u32 = 0x56;

    #[test]
    fn alt_counts_from_its_press_to_its_release() {
        let (mut alt, t) = (AltSeen::default(), Instant::now());
        assert_eq!(alt.bits(t), 0);
        alt.note(u32::from(VK_LMENU.0), true, t);
        alt.note(V, true, t);
        alt.note(V, false, t);
        assert_eq!(alt.bits(t), MOD_ALT.0);
        alt.note(u32::from(VK_LMENU.0), false, t);
        assert_eq!(alt.bits(t), 0);
    }

    #[test]
    fn a_lost_release_does_not_hold_alt_forever() {
        let (mut alt, t) = (AltSeen::default(), Instant::now());
        alt.note(u32::from(VK_LMENU.0), true, t);
        assert_eq!(alt.bits(t + ALT_REPEAT_GAP), 0);
        alt.note(u32::from(VK_LMENU.0), true, t + ALT_REPEAT_GAP);
        assert_eq!(alt.bits(t + ALT_REPEAT_GAP), MOD_ALT.0);
    }
}
