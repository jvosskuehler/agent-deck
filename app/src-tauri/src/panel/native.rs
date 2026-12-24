//! Die eigenen Fenster ohne Umweg über Tauri zeigen, legen und verbergen.
//!
//! Warum nicht `show()`/`set_position()`: Tauri zeigt ein Fenster mit `SW_SHOW` und
//! aktiviert es damit. Das Panel klappt aber auf, wenn der Zeiger den Griff streift;
//! dabei darf es dem Editor nicht den Tastaturfokus nehmen. `SetWindowPos` mit
//! `SWP_NOACTIVATE` zeigt und legt in einem Schritt, in physischen Pixeln, immer oben.
//!
//! Nur für Panel, Griff und Tooltip, und nur für Fenster dieses Prozesses. Trotzdem hält
//! sich alles an das Schutzgitter: in Tests passiert nichts.

use deck_core::dock::Area;
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, GetDoubleClickTime, VK_LBUTTON, VK_RBUTTON};
use windows::Win32::UI::WindowsAndMessaging::{
    GW_HWNDPREV, GWL_EXSTYLE, GetCursorPos, GetSystemMetrics, GetWindow, GetWindowLongPtrW, GetWindowRect, HWND_TOP, HWND_TOPMOST, HWND_NOTOPMOST, IsIconic, IsWindowVisible, SM_CXDOUBLECLK, SM_CYDOUBLECLK, SM_SWAPBUTTON, SW_HIDE,
    SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOOWNERZORDER, SWP_NOZORDER, SWP_SHOWWINDOW, SetWindowLongPtrW, SetWindowPos, ShowWindow, WS_EX_LAYERED, WS_EX_TOPMOST, WS_EX_TRANSPARENT,
};

fn hwnd(raw: isize) -> HWND {
    HWND(raw as *mut core::ffi::c_void)
}

fn allowed() -> bool {
    !cfg!(test) && !deck_win::effects_forbidden()
}

/// Fenster auf `rect` legen und zeigen, ohne es zu aktivieren.
pub fn show_at(raw: isize, rect: Area) {
    place(raw, rect, true);
}

/// Fenster auf `rect` legen (sichtbar bleibt es, wie es war).
pub fn move_to(raw: isize, rect: Area) {
    place(raw, rect, false);
}

/// Fenster auf `rect` legen, ohne seine Z-Ordnung anzufassen. Für Dialoge: einer, der
/// gerade nicht „immer oben“ ist (`ui_windows::step_back`), würde es sonst mit jedem
/// Wachsen wieder und verdeckte das Fenster, dem er Platz gemacht hat.
pub fn move_in_place(raw: isize, r: Area) {
    if !allowed() || raw == 0 {
        return;
    }
    let flags = SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_NOZORDER;
    // SAFETY: eigenes Fenster; SetWindowPos liest nur die übergebenen Werte.
    let _ = unsafe { SetWindowPos(hwnd(raw), None, r.left, r.top, r.width().max(1), r.height().max(1), flags) };
}

fn place(raw: isize, r: Area, show: bool) {
    if !allowed() || raw == 0 {
        return;
    }
    let mut flags = SWP_NOACTIVATE | SWP_NOOWNERZORDER;
    if show {
        flags |= SWP_SHOWWINDOW;
        // Ein minimiertes Fenster (Win+M, „Alle Fenster minimieren“) liegt bei -32000 und
        // bleibt dort: `SetWindowPos` holt es nicht zurück, der Griff wäre für immer
        // unsichtbar (10.11.2026). Erst wiederherstellen, ohne zu aktivieren.
        // SAFETY: eigenes Fenster.
        if unsafe { IsIconic(hwnd(raw)) }.as_bool() {
            let _ = unsafe { ShowWindow(hwnd(raw), SW_SHOWNOACTIVATE) };
        }
    }
    // SAFETY: eigenes Fenster; SetWindowPos liest nur die übergebenen Werte.
    let _ = unsafe { SetWindowPos(hwnd(raw), Some(HWND_TOPMOST), r.left, r.top, r.width().max(1), r.height().max(1), flags) };
}

/// Fenster auf `rect` legen und zeigen, ohne es zu aktivieren, direkt unter `above` (ein
/// eigenes Fenster „immer im Vordergrund“): der Griff liegt unter dem Panel, das über ihn
/// hinweg ein- und ausgleitet.
pub fn show_below(raw: isize, rect: Area, above: isize) {
    if !allowed() || raw == 0 {
        return;
    }
    let after = if above == 0 { HWND_TOPMOST } else { hwnd(above) };
    let flags = SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_SHOWWINDOW;
    // SAFETY: eigenes Fenster; `above` dient nur als Bezug in der Z-Ordnung.
    let _ = unsafe { SetWindowPos(hwnd(raw), Some(after), rect.left, rect.top, rect.width().max(1), rect.height().max(1), flags) };
}

/// Fenster auf `rect` legen und zeigen, ohne es zu aktivieren, in der Z-Ordnung direkt
/// hinter `behind` (ein fremdes Fenster; für das Info-Fenster das vorderste Agentenfenster).
/// Nicht „immer oben“: es soll mit den Agenten nach hinten gehen, wenn etwas anderes vorn liegt.
pub fn show_behind(raw: isize, rect: Area, behind: isize) {
    if !allowed() || raw == 0 {
        return;
    }
    let after = if behind == 0 { HWND_NOTOPMOST } else { hwnd(behind) };
    let flags = SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_SHOWWINDOW;
    // SAFETY: eigenes Fenster; `behind` dient nur als Bezug in der Z-Ordnung.
    let _ = unsafe { SetWindowPos(hwnd(raw), Some(after), rect.left, rect.top, rect.width().max(1), rect.height().max(1), flags) };
}

/// Fenster auf `rect` legen und zeigen, ohne es zu aktivieren, in der Z-Ordnung direkt
/// ÜBER `agent` (ein fremdes Fenster), aber nicht „immer oben“: unter das nächste normale
/// Fenster, das über dem Agenten liegt (Fenster „immer oben“ und das eigene werden
/// übersprungen). Liegt der Agent vorn, kommt es ganz nach vorn in die normale Ebene.
/// Für das Kommentar-Fenster: sichtbar über den Agenten, nie über einem Browser davor.
pub fn show_above(raw: isize, rect: Area, agent: isize) {
    if !allowed() || raw == 0 {
        return;
    }
    let mut after = HWND_TOP;
    if agent != 0 {
        // SAFETY: reine Abfragen der Z-Ordnung; ein ungültiges Fenster beendet die Suche.
        let mut prev = unsafe { GetWindow(hwnd(agent), GW_HWNDPREV) }.ok();
        while let Some(h) = prev.filter(|h| !h.is_invalid()) {
            let topmost = unsafe { GetWindowLongPtrW(h, GWL_EXSTYLE) } as u32 & WS_EX_TOPMOST.0 != 0;
            if h != hwnd(raw) && !topmost {
                after = h;
                break;
            }
            prev = unsafe { GetWindow(h, GW_HWNDPREV) }.ok();
        }
    }
    let flags = SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_SHOWWINDOW;
    // SAFETY: eigenes Fenster; `after` dient nur als Bezug in der Z-Ordnung.
    let _ = unsafe { SetWindowPos(hwnd(raw), Some(after), rect.left, rect.top, rect.width().max(1), rect.height().max(1), flags) };
}

pub fn hide(raw: isize) {
    if !allowed() || raw == 0 {
        return;
    }
    // SAFETY: eigenes Fenster.
    let _ = unsafe { ShowWindow(hwnd(raw), SW_HIDE) };
}

/// Wo das Fenster wirklich liegt, in physischen Pixeln.
pub fn rect_of(raw: isize) -> Option<Area> {
    let mut r = RECT::default();
    // SAFETY: reine Abfrage, schreibt nur in `r`.
    (raw != 0 && unsafe { GetWindowRect(hwnd(raw), &mut r) }.is_ok()).then(|| Area::new(r.left, r.top, r.right, r.bottom))
}

pub fn is_visible(raw: isize) -> bool {
    // SAFETY: reine Abfrage.
    raw != 0 && unsafe { IsWindowVisible(hwnd(raw)) }.as_bool()
}

/// Zeigerposition in physischen Pixeln (die App ist Per-Monitor-V2).
pub fn cursor() -> Option<(i32, i32)> {
    let mut p = POINT::default();
    // SAFETY: schreibt nur in `p`.
    unsafe { GetCursorPos(&mut p) }.ok().map(|_| (p.x, p.y))
}

/// Ist die primäre Maustaste gedrückt? (`GetAsyncKeyState` meldet physische Tasten: bei
/// vertauschten Tasten ist die primäre die rechte.)
pub fn primary_button_down() -> bool {
    // SAFETY: reine Abfragen.
    let swapped = unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0;
    let key = if swapped { VK_RBUTTON } else { VK_LBUTTON };
    // SAFETY: reine Abfrage; das oberste Bit heißt „gerade gedrückt“.
    (unsafe { GetAsyncKeyState(i32::from(key.0)) } as u16 & 0x8000) != 0
}

/// Doppelklick-Regel, wie Windows sie eingestellt hat (Zeit, Rechteck in Pixeln).
pub fn double_click_rule() -> deck_core::standby_press::DoubleRule {
    let base = deck_core::standby_press::DoubleRule::default();
    // SAFETY: reine Abfragen.
    let (ms, w, h) = unsafe { (GetDoubleClickTime(), GetSystemMetrics(SM_CXDOUBLECLK), GetSystemMetrics(SM_CYDOUBLECLK)) };
    deck_core::standby_press::DoubleRule {
        max_s: if ms > 0 { f64::from(ms) / 1000.0 } else { base.max_s },
        width: if w > 0 { w } else { base.width },
        height: if h > 0 { h } else { base.height },
    }
}

/// Klicks durchlassen oder annehmen (`WS_EX_TRANSPARENT`), nur wenn es sich ändert. Direkt
/// statt über Tauri: dessen Setter läuft über die Ereignisschleife und kam in der VM erst
/// 100 bis 400 ms später an, ein schneller Klick auf eine Marke ging so ins Leere.
pub fn set_click_through(raw: isize, through: bool) {
    if raw == 0 || !allowed() {
        return;
    }
    // SAFETY: liest und setzt nur Stilbits eines eigenen Fensters.
    unsafe {
        let ex = GetWindowLongPtrW(hwnd(raw), GWL_EXSTYLE);
        let bits = (WS_EX_TRANSPARENT.0 | WS_EX_LAYERED.0) as isize;
        let want = if through { ex | bits } else { ex & !(WS_EX_TRANSPARENT.0 as isize) };
        if want != ex {
            SetWindowLongPtrW(hwnd(raw), GWL_EXSTYLE, want);
        }
    }
}

/// Ein `WS_EX_LAYERED`-Fenster ohne eigene Deckkraft nimmt Klicks nur auf der Fläche an,
/// die es beim Setzen des Stils hatte, auch nachdem es größer geworden ist. Den Stil kurz
/// wegnehmen und wieder setzen legt diese Fläche in der aktuellen Größe neu an.
pub fn refresh_hit_area(raw: isize) {
    if raw == 0 || !allowed() {
        return;
    }
    // SAFETY: liest und setzt nur Stilbits eines eigenen Fensters.
    unsafe {
        let ex = GetWindowLongPtrW(hwnd(raw), GWL_EXSTYLE);
        if ex & WS_EX_LAYERED.0 as isize == 0 {
            return;
        }
        SetWindowLongPtrW(hwnd(raw), GWL_EXSTYLE, ex & !((WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0) as isize));
        SetWindowLongPtrW(hwnd(raw), GWL_EXSTYLE, ex);
    }
}
