//! Text in die Zwischenablage legen, ein Bild aus ihr lesen.

use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::{CF_DIB, CF_UNICODETEXT};
use windows::Win32::UI::WindowsAndMessaging::MB_ICONWARNING;
use windows::core::w;

use crate::guard;
use crate::types::{Error, Result};

pub fn set_text(text: &str) -> Result<()> {
    guard::check("clipboard")?;
    let wide: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    // SAFETY: der Block ist groß genug für `wide`; nach SetClipboardData gehört er Windows,
    // bei einem Fehler davor wird er freigegeben.
    unsafe {
        let block = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2).map_err(|e| Error::win("GlobalAlloc", e))?;
        std::ptr::copy_nonoverlapping(wide.as_ptr(), GlobalLock(block).cast(), wide.len());
        let _ = GlobalUnlock(block);
        let placed = OpenClipboard(None).and_then(|()| {
            let set = EmptyClipboard().and_then(|()| SetClipboardData(u32::from(CF_UNICODETEXT.0), Some(HANDLE(block.0))));
            let _ = CloseClipboard();
            set.map(|_| ())
        });
        placed.map_err(|e| {
            let _ = GlobalFree(Some(block));
            Error::win("SetClipboardData", e)
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ClipPicture {
    /// Fertig als PNG (Browser, Snipping Tool).
    Png(Vec<u8>),
    /// Kopf und Pixel, siehe `deck_core::dib`.
    Dib(Vec<u8>),
}

fn png_format() -> u32 {
    // SAFETY: gültige Zeichenkette; derselbe Name liefert immer dieselbe Nummer.
    unsafe { RegisterClipboardFormatW(w!("PNG")) }
}

/// Liegt ein Bild in der Zwischenablage? Schnell genug für einen Tastatur-Haken.
pub fn has_picture() -> bool {
    // SAFETY: reine Abfragen.
    unsafe { IsClipboardFormatAvailable(u32::from(CF_DIB.0)).is_ok() || IsClipboardFormatAvailable(png_format()).is_ok() }
}

/// Das Bild lesen; PNG zuerst, es ist verlustfrei und fertig.
pub fn picture() -> Option<ClipPicture> {
    // Ein anderes Programm hält sie oft gerade für einen Moment offen.
    // SAFETY: ohne Fenster geöffnet, unten wieder geschlossen.
    let open = (0..10).any(|n| {
        if n > 0 {
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        unsafe { OpenClipboard(None) }.is_ok()
    });
    if !open {
        return None;
    }
    let found = bytes(png_format()).map(ClipPicture::Png).or_else(|| bytes(u32::from(CF_DIB.0)).map(ClipPicture::Dib));
    // SAFETY: die eben geöffnete.
    let _ = unsafe { CloseClipboard() };
    found
}

/// Nur bei offener Zwischenablage.
fn bytes(format: u32) -> Option<Vec<u8>> {
    // SAFETY: der Block gehört Windows und bleibt gültig, solange die Zwischenablage offen
    // ist; gelesen werden genau `GlobalSize` Bytes.
    unsafe {
        let block = HGLOBAL(GetClipboardData(format).ok()?.0);
        let (at, size) = (GlobalLock(block), GlobalSize(block));
        let out = (!at.is_null() && size > 0).then(|| std::slice::from_raw_parts(at.cast::<u8>(), size).to_vec());
        let _ = GlobalUnlock(block);
        out
    }
}

/// Der Warnton von Windows: ein Einfügen ging schief, ein Fenster dafür wäre zu viel.
pub fn beep() {
    if guard::check("beep").is_ok() {
        // SAFETY: ohne Zeiger.
        let _ = unsafe { windows::Win32::System::Diagnostics::Debug::MessageBeep(MB_ICONWARNING) };
    }
}
