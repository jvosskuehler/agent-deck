//! Ein fast unsichtbares Fenster über der Vorschau der Standby-Ablage, das das Mausrad
//! selbst bekommt. Das Vorschaubild lässt Eingaben durch; ohne Abdeckung ginge das
//! Zwei-Finger-Scrollen eines Precision Touchpads an das fremde Fenster darunter, und
//! nutzt das DirectManipulation (Chromium, XAML), sieht kein Maus-Haken ein Rad-Ereignis.
//! Über diesem Fenster ohne DirectManipulation liefert Windows das Scrollen als
//! `WM_MOUSEWHEEL` hierher. Klicks schluckt es, ohne aktiv zu werden.
//!
//! Ein eigener Thread besitzt das Fenster und wartet nur auf Nachrichten, damit das Rad
//! ohne Verzug ankommt. Zeigen und Verstecken gehen von jedem Thread aus, ohne zu warten.

use std::sync::OnceLock;
use std::sync::mpsc::channel;
use std::time::Duration;

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{BLACK_BRUSH, GetStockObject, HBRUSH};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, HWND_TOPMOST, IDC_ARROW, LWA_ALPHA, LoadCursorW,
    MA_NOACTIVATE, MSG, RegisterClassExW, SWP_ASYNCWINDOWPOS, SWP_HIDEWINDOW, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SetLayeredWindowAttributes, SetWindowPos,
    TranslateMessage, WM_MOUSEACTIVATE, WM_MOUSEWHEEL, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::w;

use crate::guard;
use crate::types::{Error, Hwnd, Rect, Result};

type Handler = Box<dyn Fn(i32, (i32, i32)) + Send + Sync>;

static HANDLER: OnceLock<Handler> = OnceLock::new();

unsafe extern "system" fn wndproc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEWHEEL => {
            let delta = i32::from((wp.0 >> 16) as u16 as i16);
            let at = (i32::from(lp.0 as u16 as i16), i32::from((lp.0 >> 16) as u16 as i16));
            if let Some(f) = HANDLER.get() {
                f(delta, at);
            }
            LRESULT(0)
        }
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        // SAFETY: alles andere an die Standardbehandlung.
        _ => unsafe { DefWindowProcW(h, msg, wp, lp) },
    }
}

/// Griff auf das Abdeckfenster; `Send + Sync`, billig zu kopieren.
#[derive(Clone, Copy)]
pub struct WheelCover {
    hwnd: Hwnd,
}

impl WheelCover {
    /// Fenster und Thread anlegen; `on_wheel` bekommt Ausschlag (positiv = nach oben) und
    /// Zeigerlage in Bildschirmpixeln. Nur einmal je Prozess.
    pub fn start(on_wheel: impl Fn(i32, (i32, i32)) + Send + Sync + 'static) -> Result<WheelCover> {
        guard::check("wheel_cover")?;
        if HANDLER.set(Box::new(on_wheel)).is_err() {
            return Err(Error::Rejected("wheel_cover läuft schon".into()));
        }
        let (tx, rx) = channel();
        std::thread::Builder::new()
            .name("peek-wheel".into())
            .spawn(move || {
                let made = create();
                let ok = made.is_ok();
                let _ = tx.send(made);
                if ok {
                    pump();
                }
            })
            .map_err(|e| Error::Rejected(format!("Thread peek-wheel: {e}")))?;
        let hwnd = rx.recv_timeout(Duration::from_secs(2)).map_err(|_| Error::Rejected("peek-wheel antwortet nicht".into()))??;
        Ok(WheelCover { hwnd })
    }

    /// Über `area` legen, zuoberst, ohne zu aktivieren.
    pub fn cover(&self, area: Rect) {
        let flags = SWP_SHOWWINDOW | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS;
        // SAFETY: eigenes Fenster; asynchron, falls sein Thread gerade beschäftigt ist.
        let _ = unsafe { SetWindowPos(self.hwnd.h(), Some(HWND_TOPMOST), area.left, area.top, area.width(), area.height(), flags) };
    }

    pub fn uncover(&self) {
        let flags = SWP_HIDEWINDOW | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
        // SAFETY: wie oben.
        let _ = unsafe { SetWindowPos(self.hwnd.h(), None, 0, 0, 0, 0, flags) };
    }
}

fn create() -> Result<Hwnd> {
    let class = w!("AgentDeckWheelCover");
    let ex = WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_LAYERED;
    // SAFETY: statischer Klassenname, Prozedur eine echte extern-Funktion, Standard-Cursor
    // und -Pinsel des Systems.
    unsafe {
        let hinst = GetModuleHandleW(None).map_err(|e| Error::win("GetModuleHandleW", e))?;
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wndproc),
            hInstance: hinst.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
            lpszClassName: class,
            ..Default::default()
        };
        RegisterClassExW(&wc);
        let hwnd = CreateWindowExW(ex, class, w!("Agent Deck Vorschau-Rad"), WS_POPUP, 0, 0, 1, 1, None, None, Some(hinst.into()), None)
            .map_err(|e| Error::win("CreateWindowExW", e))?;
        // Deckkraft 1 statt 0: ein ganz durchsichtiges Fenster bekäme keine Mauseingabe.
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 1, LWA_ALPHA);
        Ok(Hwnd(hwnd.0 as isize))
    }
}

fn pump() {
    let mut msg = MSG::default();
    // SAFETY: Nachrichtenschleife dieses Threads mit lokaler Struktur.
    unsafe {
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
