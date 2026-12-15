//! Das Fenster eines Vorschaubildes ([`crate::thumbs`]): ein durchklickbares, nie aktives
//! Topmost-Popup, in das DWM das lebende Bild eines anderen Fensters legt
//! (`DwmRegisterThumbnail`).
//!
//! Der Ring ist der Fensterhintergrund: die Fläche wird in der Ringfarbe gefüllt, das Bild
//! liegt um die Ringbreite eingerückt darüber. Das Bild selbst zeichnet DWM beim
//! Zusammensetzen, es kostet hier keinen Aufwand je Bildschirmbild.
//!
//! Eigene Fensterklasse statt [`crate::frame_window`]: dieses Fenster malt seinen
//! Hintergrund selbst (`WM_ERASEBKGND`), die Farbe steht in `GWLP_USERDATA`.
//!
//! An den Thread gebunden, der es anlegt; dessen Schleife ruft `pump_messages`.

use std::marker::PhantomData;

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION, DWM_TNP_SOURCECLIENTAREAONLY,
    DWM_TNP_VISIBLE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUNDSMALL, DwmRegisterThumbnail,
    DwmSetWindowAttribute, DwmUnregisterThumbnail, DwmUpdateThumbnailProperties,
};
use windows::Win32::Graphics::Gdi::{
    CreateSolidBrush, DeleteObject, FillRect, HDC, RDW_ERASE, RDW_INVALIDATE, RDW_UPDATENOW, RedrawWindow,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW, DestroyWindow, GWLP_USERDATA, GetClientRect,
    GetWindowLongPtrW, HWND_TOPMOST, IsWindow, LWA_ALPHA, RegisterClassExW, SW_HIDE, SWP_NOACTIVATE, SWP_NOOWNERZORDER,
    SWP_NOSIZE, SWP_SHOWWINDOW, SetLayeredWindowAttributes, SetWindowLongPtrW, SetWindowPos,
    ShowWindow, WM_ERASEBKGND, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{BOOL, w};

use crate::arrange::no_transitions;
use crate::guard;
use crate::thumbs_motion::{colorref, inner};
use crate::types::{Error, Hwnd, Rect, Result};

unsafe extern "system" fn wndproc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: Der HDC in `wp` gilt für die Dauer der Nachricht; der Pinsel lebt nur in
    // diesem Block. Alles andere geht an die Standardbehandlung (deren WM_PAINT ruft
    // BeginPaint und damit WM_ERASEBKGND).
    unsafe {
        if msg == WM_ERASEBKGND {
            let mut rc = RECT::default();
            if GetClientRect(h, &mut rc).is_ok() {
                let brush = CreateSolidBrush(COLORREF(GetWindowLongPtrW(h, GWLP_USERDATA) as u32));
                FillRect(HDC(wp.0 as *mut core::ffi::c_void), &rc, brush);
                let _ = DeleteObject(brush.into());
                return LRESULT(1);
            }
        }
        DefWindowProcW(h, msg, wp, lp)
    }
}

/// Ein Vorschaufenster. Unsichtbar, bis [`ThumbWindow::show`] ein Quellfenster bekommt.
pub(crate) struct ThumbWindow {
    hwnd: HWND,
    /// Das bei DWM angemeldete Bild (`HTHUMBNAIL`) und sein Quellfenster.
    thumb: Option<(isize, Hwnd)>,
    ring_rgb: u32,
    ring_px: i32,
    rect: Rect,
    shown: bool,
    /// Deckkraft von Bild und Ring (0..255).
    alpha: u8,
    _not_send: PhantomData<*const ()>,
}

impl ThumbWindow {
    pub fn new() -> Result<ThumbWindow> {
        guard::check("thumbs")?;
        let class = w!("AgentDeckThumb");
        let ex = WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_LAYERED | WS_EX_TRANSPARENT;
        // SAFETY: statischer Klassenname, Prozedur eine echte extern-Funktion. Die zweite
        // Registrierung derselben Klasse scheitert harmlos (ERROR_CLASS_ALREADY_EXISTS).
        let hwnd = unsafe {
            let hinst = GetModuleHandleW(None).map_err(|e| Error::win("GetModuleHandleW", e))?;
            let wc = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                // Bei neuer Größe alles neu füllen: der Ring liegt am Rand.
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(wndproc),
                hInstance: hinst.into(),
                lpszClassName: class,
                ..Default::default()
            };
            RegisterClassExW(&wc);
            CreateWindowExW(ex, class, w!("Agent Deck Vorschau"), WS_POPUP, 0, 0, 1, 1, None, None, Some(hinst.into()), None)
                .map_err(|e| Error::win("CreateWindowExW", e))?
        };
        let corners = DWMWCP_ROUNDSMALL.0;
        // SAFETY: eigenes Fenster, Zeiger auf einen lokalen Wert passender Größe. Ein
        // Layered-Fenster ist erst nach SetLayeredWindowAttributes sichtbar. Runde Ecken
        // kennt erst Windows 11; ältere lehnen ab, dann bleiben sie eckig.
        unsafe {
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA);
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&raw const corners).cast(),
                size_of::<i32>() as u32,
            );
        }
        no_transitions(Hwnd(hwnd.0 as isize));
        Ok(ThumbWindow {
            hwnd,
            thumb: None,
            ring_rgb: 0,
            ring_px: 0,
            rect: Rect::default(),
            shown: false,
            alpha: 255,
            _not_send: PhantomData,
        })
    }

    /// Wo das Fenster liegt, solange es gezeigt wird.
    pub fn rect(&self) -> Option<Rect> {
        self.shown.then_some(self.rect)
    }

    /// Das Bild von `src` auf `rect` mit Deckkraft `alpha` zeigen. `false`: `src` ist kein
    /// Fenster oder DWM lehnt ab; das Fenster ist dann versteckt.
    pub fn show(&mut self, src: Hwnd, rect: Rect, ring_rgb: u32, ring_px: i32, alpha: u8) -> bool {
        if rect.is_empty() || !self.attach(src) {
            self.hide();
            return false;
        }
        // Vor dem Zeigen: ein Bild, das einblenden soll, darf nicht ein Bild lang voll stehen.
        self.set_alpha(alpha);
        let recolour = ring_rgb != self.ring_rgb || ring_px != self.ring_px || !self.shown;
        self.ring_rgb = ring_rgb;
        self.ring_px = ring_px;
        self.rect = rect;
        // SAFETY: eigenes Fenster; die Farbe reist als Zahl im Fensterspeicher.
        unsafe {
            SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, colorref(ring_rgb) as isize);
            let flags = SWP_SHOWWINDOW | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
            let _ = SetWindowPos(self.hwnd, Some(HWND_TOPMOST), rect.left, rect.top, rect.width(), rect.height(), flags);
        }
        self.shown = true;
        if !self.fit_picture() {
            self.hide();
            return false;
        }
        if recolour {
            self.repaint();
        }
        true
    }

    /// Das gezeigte Fenster nach `rect` legen, mit genau einem `SetWindowPos`. Ohne
    /// Größenwechsel ist das ein reines Verschieben: kein Malen, kein neues Bildziel.
    pub fn place(&mut self, rect: Rect) {
        if !self.shown || rect == self.rect || rect.is_empty() {
            return;
        }
        let resized = (rect.width(), rect.height()) != (self.rect.width(), self.rect.height());
        // Ohne SWP_NOZORDER: die Bühne der Ablage ist auch „immer oben“ und käme sonst über
        // das Bild, sobald Windows sie neu einreiht.
        let mut flags = SWP_NOACTIVATE | SWP_NOOWNERZORDER;
        if !resized {
            flags |= SWP_NOSIZE;
        }
        // SAFETY: eigenes Fenster.
        let moved = unsafe { SetWindowPos(self.hwnd, Some(HWND_TOPMOST), rect.left, rect.top, rect.width(), rect.height(), flags) };
        if moved.is_err() {
            return;
        }
        self.rect = rect;
        if resized {
            self.fit_picture();
            // Gleich malen statt auf WM_PAINT zu warten: sonst fehlt dem größer gewordenen
            // Fenster für ein Bild der Ring an der rechten und unteren Kante.
            self.repaint();
        }
    }

    /// Deckkraft von Ring und Bild. Beide Wege, weil die DWM das Bild als eigene Ebene
    /// über das Fenster legt und es nicht in jeder Windows-Fassung mit ausblendet.
    pub fn set_alpha(&mut self, alpha: u8) {
        if alpha == self.alpha {
            return;
        }
        self.alpha = alpha;
        // SAFETY: eigenes Layered-Fenster.
        let _ = unsafe { SetLayeredWindowAttributes(self.hwnd, COLORREF(0), alpha, LWA_ALPHA) };
        if self.shown {
            self.fit_picture();
        }
    }

    pub fn hide(&mut self) {
        if std::mem::take(&mut self.shown) {
            // SAFETY: eigenes Fenster.
            let _ = unsafe { ShowWindow(self.hwnd, SW_HIDE) };
        }
        self.detach();
    }

    /// Dafür sorgen, dass das Bild von `src` angemeldet ist (neu anmelden nur bei Wechsel).
    fn attach(&mut self, src: Hwnd) -> bool {
        if matches!(self.thumb, Some((_, old)) if old == src) {
            return true;
        }
        self.detach();
        // SAFETY: Handles als Werte, Windows prüft sie selbst.
        let id = unsafe {
            if src.is_null() || !IsWindow(Some(src.h())).as_bool() {
                return false;
            }
            DwmRegisterThumbnail(self.hwnd, src.h())
        };
        match id {
            Ok(id) => {
                self.thumb = Some((id, src));
                true
            }
            Err(_) => false,
        }
    }

    fn detach(&mut self) {
        if let Some((id, _)) = self.thumb.take() {
            // SAFETY: die Kennung stammt aus DwmRegisterThumbnail und wird genau einmal abgemeldet.
            let _ = unsafe { DwmUnregisterThumbnail(id) };
        }
    }

    /// Das Bild in die Fensterfläche legen, ringsum um die Ringbreite eingerückt.
    fn fit_picture(&self) -> bool {
        let Some((id, _)) = self.thumb else {
            return false;
        };
        let dest = inner((self.rect.width(), self.rect.height()), self.ring_px);
        let props = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_OPACITY | DWM_TNP_VISIBLE | DWM_TNP_SOURCECLIENTAREAONLY,
            rcDestination: RECT { left: dest.left, top: dest.top, right: dest.right, bottom: dest.bottom },
            rcSource: RECT::default(),
            opacity: self.alpha,
            fVisible: BOOL::from(true),
            fSourceClientAreaOnly: BOOL::from(false),
        };
        // SAFETY: Zeiger auf eine lokale, vollständig gefüllte Struktur.
        unsafe { DwmUpdateThumbnailProperties(id, &props) }.is_ok()
    }

    fn repaint(&self) {
        // SAFETY: eigenes Fenster; malt synchron im eigenen Thread.
        let _ = unsafe { RedrawWindow(Some(self.hwnd), None, None, RDW_INVALIDATE | RDW_ERASE | RDW_UPDATENOW) };
    }
}

impl Drop for ThumbWindow {
    fn drop(&mut self) {
        self.detach();
        // SAFETY: eigenes Fenster, im Thread, der es angelegt hat.
        let _ = unsafe { DestroyWindow(self.hwnd) };
    }
}
