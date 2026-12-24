//! Weckt einen wartenden Thread, sobald ein anderes Fenster nach vorn kommt
//! (`EVENT_SYSTEM_FOREGROUND`) oder ein Fenster der beobachteten Klasse seine Lage ändert
//! (`EVENT_OBJECT_LOCATIONCHANGE`). Ohne Haken im fremden Prozess: Windows stellt die
//! Ereignisse dem Thread zu, der [`ForegroundWatch::new`] aufgerufen hat, während er
//! Nachrichten holt.

use std::marker::PhantomData;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    EVENT_OBJECT_LOCATIONCHANGE, EVENT_SYSTEM_FOREGROUND, GetClassNameW, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, OBJID_WINDOW,
    PostThreadMessageW, QS_ALLINPUT, WINEVENT_OUTOFCONTEXT, WM_NULL,
};

use crate::frame_window::pump_messages;
use crate::guard;
use crate::types::{Error, Result};

static CHANGED: AtomicBool = AtomicBool::new(false);
static MOVED: AtomicBool = AtomicBool::new(false);
static WAKE: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// Die Fensterklasse, deren Lageänderungen wecken (UTF-16, ohne Null).
    static WATCHED: std::cell::RefCell<Vec<u16>> = const { std::cell::RefCell::new(Vec::new()) };
}

unsafe extern "system" fn on_event(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
    CHANGED.store(true, Ordering::SeqCst);
}

unsafe extern "system" fn on_location(_: HWINEVENTHOOK, _: u32, hwnd: HWND, object: i32, child: i32, _: u32, _: u32) {
    // Auch Mauszeiger und Eingabemarken melden Lagen, bei jeder Bewegung: die gehen sofort weg.
    if object != OBJID_WINDOW.0 || child != 0 || hwnd.is_invalid() {
        return;
    }
    let mut name = [0u16; 64];
    // SAFETY: reine Abfrage in einen eigenen Puffer.
    let n = unsafe { GetClassNameW(hwnd, &mut name) } as usize;
    if WATCHED.with(|w| *w.borrow() == name[..n.min(name.len())]) {
        MOVED.store(true, Ordering::SeqCst);
    }
}

/// Was seit dem letzten [`ForegroundWatch::wait`] geschehen ist.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Woken {
    /// Ein anderes Fenster kam nach vorn.
    pub foreground: bool,
    /// Ein Fenster der beobachteten Klasse hat seine Lage geändert.
    pub moved: bool,
}

/// Weckt den Thread einer [`ForegroundWatch`] aus [`ForegroundWatch::wait`], von jedem Thread aus.
#[derive(Clone, Copy, Debug)]
pub struct Waker(u32);

impl Waker {
    pub fn wake(self) {
        WAKE.store(true, Ordering::SeqCst);
        // SAFETY: eine leere Nachricht an einen Thread; ist er weg, scheitert sie still.
        let _ = unsafe { PostThreadMessageW(self.0, WM_NULL, WPARAM(0), LPARAM(0)) };
    }
}

/// Der Haken auf Vordergrundwechsel, gebunden an den Thread, der ihn setzt.
pub struct ForegroundWatch {
    hook: HWINEVENTHOOK,
    /// Lageänderungen der beobachteten Klasse; fehlt er, bleibt es beim Vordergrund.
    location: Option<HWINEVENTHOOK>,
    _not_send: PhantomData<*const ()>,
}

impl ForegroundWatch {
    /// `class`: Lageänderungen von Fenstern dieser Klasse wecken ebenfalls.
    pub fn new(class: &str) -> Result<ForegroundWatch> {
        guard::check("foreground_watch")?;
        // SAFETY: `on_event` ist eine echte extern-Funktion; außerhalb des Prozesses gesetzt
        // ruft Windows sie in diesem Thread.
        let hook = unsafe {
            SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, None, Some(on_event), 0, 0, WINEVENT_OUTOFCONTEXT)
        };
        if hook.is_invalid() {
            return Err(Error::Helper("SetWinEventHook ohne Haken".into()));
        }
        WATCHED.with(|w| *w.borrow_mut() = class.encode_utf16().collect());
        // SAFETY: wie oben.
        let location = unsafe {
            SetWinEventHook(EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE, None, Some(on_location), 0, 0, WINEVENT_OUTOFCONTEXT)
        };
        Ok(ForegroundWatch { hook, location: (!location.is_invalid()).then_some(location), _not_send: PhantomData })
    }

    pub fn waker(&self) -> Waker {
        // SAFETY: reine Abfrage.
        Waker(unsafe { GetCurrentThreadId() })
    }

    /// Höchstens `timeout` warten und dabei Nachrichten abarbeiten; sagt, was seit dem letzten
    /// Aufruf geschehen ist. Kehrt nur früher zurück, wenn etwas davon geschah oder ein
    /// [`Waker`] rief: jede Mausbewegung im System stellt hier Ereignisse zu, die nichts bedeuten.
    pub fn wait(&self, timeout: Duration) -> Woken {
        let until = Instant::now() + timeout;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            // Aufgerundet: ein Rest unter 1 ms liefe sonst als Warten ohne Pause im Kreis.
            let ms = left.as_micros().div_ceil(1000).min(u128::from(u32::MAX - 1)) as u32;
            // SAFETY: keine Handles, nur auf Nachrichten oder die Zeit warten.
            unsafe { MsgWaitForMultipleObjectsEx(None, ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
            pump_messages();
            let called = WAKE.swap(false, Ordering::SeqCst);
            if called || ms == 0 || CHANGED.load(Ordering::SeqCst) || MOVED.load(Ordering::SeqCst) {
                break;
            }
        }
        Woken { foreground: CHANGED.swap(false, Ordering::SeqCst), moved: MOVED.swap(false, Ordering::SeqCst) }
    }
}

impl Drop for ForegroundWatch {
    fn drop(&mut self) {
        // SAFETY: die eigenen Haken.
        unsafe {
            let _ = UnhookWinEvent(self.hook);
            if let Some(l) = self.location {
                let _ = UnhookWinEvent(l);
            }
        }
    }
}
