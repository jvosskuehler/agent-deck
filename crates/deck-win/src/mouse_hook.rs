//! Ein systemweiter Maus-Haken für Maustasten und Mausrad (`WH_MOUSE_LL`) samt eigener Schleife:
//! die Grundlage für das Scrollen mit der mittleren Taste und in der Vorschau der Ablage.
//!
//! Windows ruft den Haken im Thread auf, der ihn gesetzt hat, und nimmt ihn still wieder
//! weg, wenn der zu langsam antwortet. Darum gehört er in einen eigenen Thread, der sonst
//! nichts tut: [`run`] blockiert ihn. Mausbewegungen gehen ungeprüft durch.

use std::cell::RefCell;
use std::time::Duration;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GA_ROOT, GetAncestor, GetCursorPos, MSLLHOOKSTRUCT, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx,
    PostMessageW, QS_ALLINPUT, SetWindowsHookExW, UnhookWindowsHookEx, WH_MOUSE_LL, WHEEL_DELTA, WM_LBUTTONDOWN,
    WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEWHEEL, WM_RBUTTONDOWN, WM_XBUTTONDOWN, WindowFromPoint,
};

use crate::frame_window::pump_messages;
use crate::guard;
use crate::types::{Error, Hwnd, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    MiddleDown,
    MiddleUp,
    /// Eine andere Maustaste geht herunter.
    OtherDown,
    /// Das Mausrad, Ausschlag in Rad-Einheiten (positiv = nach oben).
    Wheel(i32),
}

type Handler = Box<dyn FnMut(Button, (i32, i32)) -> bool>;

thread_local! {
    static HANDLER: RefCell<Option<Handler>> = const { RefCell::new(None) };
}

unsafe extern "system" fn hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: bei code >= 0 zeigt lparam auf eine MSLLHOOKSTRUCT, die Windows hält.
    let info = (code >= 0).then(|| unsafe { *(lparam.0 as *const MSLLHOOKSTRUCT) });
    let button = info.and_then(|i| match wparam.0 as u32 {
        WM_MBUTTONDOWN => Some(Button::MiddleDown),
        WM_MBUTTONUP => Some(Button::MiddleUp),
        WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_XBUTTONDOWN => Some(Button::OtherDown),
        WM_MOUSEWHEEL => Some(Button::Wheel(i32::from((i.mouseData >> 16) as u16 as i16))),
        _ => None,
    });
    if let (Some(button), Some(info)) = (button, info) {
        let pt = info.pt;
        let swallow = HANDLER.with(|h| h.try_borrow_mut().ok().and_then(|mut h| h.as_mut().map(|f| f(button, (pt.x, pt.y)))));
        if swallow == Some(true) {
            return LRESULT(1);
        }
    }
    // SAFETY: unverändert weiterreichen.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// Den Haken setzen und diesen Thread ihm überlassen; kehrt nur bei einem Fehler zurück.
/// `on_button` sieht jede Maustaste und schluckt sie mit `true`. `tick` läuft nach jeder
/// Nachricht und spätestens nach der Zeit, die es selbst zuletzt genannt hat (`None` =
/// erst bei der nächsten Maustaste).
pub fn run(on_button: impl FnMut(Button, (i32, i32)) -> bool + 'static, mut tick: impl FnMut() -> Option<Duration>) -> Result<()> {
    guard::check("mouse_hook")?;
    HANDLER.with(|h| *h.borrow_mut() = Some(Box::new(on_button)));
    // SAFETY: `hook` ist eine echte extern-Funktion; ohne Modul und Thread gilt der Haken
    // systemweit und läuft in diesem Thread.
    let handle = unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(hook), None, 0) }.map_err(|e| Error::win("SetWindowsHookExW", e))?;
    let mut wait = None;
    loop {
        let ms = wait.map_or(u32::MAX, |d: Duration| d.as_millis().clamp(1, 1000) as u32);
        // SAFETY: keine Handles, nur auf Nachrichten oder die Zeit warten.
        unsafe { MsgWaitForMultipleObjectsEx(None, ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
        pump_messages();
        wait = tick();
        if guard::effects_forbidden() {
            break;
        }
    }
    // SAFETY: der eben gesetzte Haken.
    let _ = unsafe { UnhookWindowsHookEx(handle) };
    Ok(())
}

/// Wo die Maus gerade steht (Bildschirmpixel).
pub fn cursor() -> Option<(i32, i32)> {
    let mut p = POINT::default();
    // SAFETY: lokale Struktur.
    unsafe { GetCursorPos(&mut p) }.ok().map(|()| (p.x, p.y))
}

/// Das Hauptfenster unter dem Punkt.
pub fn window_at((x, y): (i32, i32)) -> Option<Hwnd> {
    // SAFETY: nur lesen; ein Punkt ohne Fenster gibt null.
    let root = unsafe {
        let w = WindowFromPoint(POINT { x, y });
        if w.is_invalid() { HWND::default() } else { GetAncestor(w, GA_ROOT) }
    };
    Hwnd::from_h(root)
}

/// Dem Fenster `notches` Rastschritte des Mausrads schicken (positiv = nach oben), als
/// stünde die Maus bei `at`. Es muss dafür weder vorn sein noch unter der Maus liegen.
pub fn wheel(hwnd: Hwnd, notches: i32, at: (i32, i32)) -> Result<()> {
    wheel_delta(hwnd, notches.clamp(-200, 200) * WHEEL_DELTA as i32, at)
}

/// Wie [`wheel`], mit dem Ausschlag in Rad-Einheiten (ein Rastschritt = 120; Touchpads
/// schicken auch kleinere).
pub fn wheel_delta(hwnd: Hwnd, delta: i32, at: (i32, i32)) -> Result<()> {
    guard::check("mouse_hook")?;
    let delta = delta.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
    let wparam = WPARAM(((delta as u16 as usize) << 16) & 0xFFFF_0000);
    let lparam = LPARAM((((at.1 as i16 as u16 as u32) << 16) | (at.0 as i16 as u16 as u32)) as isize);
    // SAFETY: ein ungültiges Fenster lässt den Aufruf scheitern.
    unsafe { PostMessageW(Some(hwnd.h()), WM_MOUSEWHEEL, wparam, lparam) }.map_err(|e| Error::win("PostMessageW", e))
}
