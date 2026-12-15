//! Die Sitzung von Windows: wann gestartet, wann angemeldet, und Bescheid beim
//! Abmelden oder Herunterfahren. Für das Wiederherstellen der Chats
//! (`deck_core::restore`).
//!
//! Das Sitzungsende kommt als `WM_QUERYENDSESSION`/`WM_ENDSESSION` an jedes sichtbare
//! wie versteckte Fenster oberster Ebene, nicht an ein reines Nachrichtenfenster
//! (`HWND_MESSAGE`). Darum ein eigenes, nie gezeigtes Popup auf einem eigenen Thread.

use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::RemoteDesktop::{
    WTS_CURRENT_SERVER_HANDLE, WTS_CURRENT_SESSION, WTSFreeMemory, WTSINFOW, WTSQuerySessionInformationW, WTSSessionInfo,
};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, MSG, RegisterClassExW, TranslateMessage, WM_ENDSESSION,
    WM_QUERYENDSESSION, WNDCLASSEXW, WS_EX_TOOLWINDOW, WS_POPUP,
};
use windows::core::{PWSTR, w};

use crate::types::{Error, Result};

fn unix_now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

/// FILETIME (100 ns seit 1601) als Unix-Sekunden; 0 bleibt 0 (unbekannt).
fn filetime_unix(ft: i64) -> f64 {
    if ft <= 0 { 0.0 } else { ft as f64 / 1e7 - 11_644_473_600.0 }
}

/// Start von Windows in Unix-Sekunden (Uhr minus Laufzeit; die Laufzeit zählt Standby mit).
pub fn boot_time() -> f64 {
    // SAFETY: reine Abfrage.
    let up = unsafe { GetTickCount64() } as f64 / 1000.0;
    unix_now() - up
}

/// Anmeldung der Sitzung, in der das Deck läuft, in Unix-Sekunden; 0 = nicht zu sagen.
pub fn logon_time() -> f64 {
    let mut buf = PWSTR::null();
    let mut bytes = 0u32;
    // SAFETY: Windows legt den Puffer an, freigegeben wird er unten; gelesen wird nur,
    // wenn er groß genug für die Struktur ist.
    unsafe {
        if WTSQuerySessionInformationW(Some(WTS_CURRENT_SERVER_HANDLE), WTS_CURRENT_SESSION, WTSSessionInfo, &mut buf, &mut bytes).is_err() || buf.is_null() {
            return 0.0;
        }
        let t = if bytes as usize >= size_of::<WTSINFOW>() { filetime_unix(buf.0.cast::<WTSINFOW>().read_unaligned().LogonTime) } else { 0.0 };
        WTSFreeMemory(buf.0.cast());
        t
    }
}

/// Was beim Sitzungsende ankommt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionEnd {
    /// Windows fragt, ob die Sitzung enden darf (das Deck sagt immer ja).
    Query,
    /// Sie endet jetzt.
    Ending,
    /// Doch nicht (ein anderes Programm hat abgelehnt).
    Cancelled,
}

type Callback = Box<dyn Fn(SessionEnd) + Send + Sync>;
static CALLBACK: OnceLock<Callback> = OnceLock::new();

unsafe extern "system" fn wndproc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let event = match msg {
        WM_QUERYENDSESSION => Some(SessionEnd::Query),
        WM_ENDSESSION if wp.0 != 0 => Some(SessionEnd::Ending),
        WM_ENDSESSION => Some(SessionEnd::Cancelled),
        _ => None,
    };
    if let (Some(e), Some(cb)) = (event, CALLBACK.get()) {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| cb(e)));
        if msg == WM_QUERYENDSESSION {
            return LRESULT(1);
        }
        return LRESULT(0);
    }
    // SAFETY: reine Weitergabe an die Standardbehandlung.
    unsafe { DefWindowProcW(h, msg, wp, lp) }
}

/// `cb` bei jeder Meldung zum Sitzungsende rufen (auf dem eigenen Thread; `cb` soll in
/// wenigen Sekunden fertig sein, Windows wartet nicht lange). Einmal je Prozess.
pub fn watch_end(cb: impl Fn(SessionEnd) + Send + Sync + 'static) -> Result<()> {
    crate::guard::check("watch_end")?;
    if CALLBACK.set(Box::new(cb)).is_err() {
        return Err(Error::Rejected("watch_end: schon angemeldet".into()));
    }
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("session-end".into())
        .spawn(move || {
            // SAFETY: statischer Klassenname, echte extern-Prozedur; das Fenster gehört diesem
            // Thread, der bis zum Prozessende seine Nachrichten pumpt.
            unsafe {
                let made = (|| {
                    let hinst = GetModuleHandleW(None).map_err(|e| Error::win("GetModuleHandleW", e))?;
                    let class = w!("AgentDeckSessionEnd");
                    let wc = WNDCLASSEXW { cbSize: size_of::<WNDCLASSEXW>() as u32, lpfnWndProc: Some(wndproc), hInstance: hinst.into(), lpszClassName: class, ..Default::default() };
                    RegisterClassExW(&wc);
                    CreateWindowExW(WS_EX_TOOLWINDOW, class, w!("Agent Deck Sitzung"), WS_POPUP, 0, 0, 0, 0, None, None, Some(hinst.into()), None)
                        .map_err(|e| Error::win("CreateWindowExW", e))
                })();
                let ok = made.is_ok();
                let _ = tx.send(made.map(|_| ()));
                if !ok {
                    return;
                }
                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        })
        .map_err(|e| Error::Rejected(format!("session-end: Thread nicht gestartet ({e})")))?;
    rx.recv().unwrap_or_else(|_| Err(Error::Rejected("session-end: Thread beendet".into())))
}

#[cfg(test)]
mod tests {
    #[test]
    fn windows_started_in_the_past_and_the_logon_is_not_before_the_start() {
        let boot = super::boot_time();
        assert!(boot > 1.6e9 && boot < super::unix_now(), "{boot}");
        let logon = super::logon_time();
        assert!(logon == 0.0 || logon > boot - 60.0, "{logon} vor {boot}");
    }
}
