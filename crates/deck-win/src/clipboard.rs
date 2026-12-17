//! Text in die Zwischenablage legen.

use windows::Win32::Foundation::{GlobalFree, HANDLE};
use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::CF_UNICODETEXT;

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
