//! Ob gerade getippt wird, ohne Tastatur-Haken. Nur lesen, und welche Taste es war, erfährt
//! niemand.

use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VIRTUAL_KEY, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN};

/// Tasten, mit denen jemand in einem Fenster arbeitet: Eingabe, Bewegen, Zeichen, Ziffernblock,
/// F1 bis F12, eingefügter Text. Ohne Umschalttasten, Medientasten und F13 bis F24.
const KEYS: [std::ops::RangeInclusive<u16>; 13] = [
    0x08..=0x09,
    0x0D..=0x0D,
    0x1B..=0x1B,
    0x20..=0x28,
    0x2D..=0x2E,
    0x30..=0x39,
    0x41..=0x5A,
    0x60..=0x6F,
    0x70..=0x7B,
    0xBA..=0xC0,
    0xDB..=0xDF,
    0xE2..=0xE2,
    0xE7..=0xE7,
];

/// Wurde seit dem letzten Aufruf eine Taste gedrückt? Kürzel mit Alt oder Windows zählen
/// nicht: Alt+Tab verlässt das Fenster. AltGr zählt.
pub fn typed() -> bool {
    // SAFETY: reine Abfrage. Oberstes Bit: gerade unten; unterstes: seit der letzten Abfrage gedrückt.
    let state = |vk: u16| unsafe { GetAsyncKeyState(i32::from(vk)) } as u16;
    let held = |vk: VIRTUAL_KEY| state(vk.0) & 0x8000 != 0;
    let leaving = held(VK_LWIN) || held(VK_RWIN) || (held(VK_MENU) && !held(VK_CONTROL));
    // Alle abfragen, auch nach dem ersten Treffer: jede Abfrage löscht ihr „seit dem letzten Mal“.
    let pressed = KEYS.into_iter().flatten().fold(false, |any, vk| (state(vk) != 0) | any);
    pressed && !leaving
}
