//! Alle Tastendrücke mitlesen (für die Sprechtaste). Verschluckt werden Esc, das eine
//! Aufnahme verwirft, eine Sprechtaste wie F9 im Terminal und jede Taste, solange im
//! Einstellungsfenster eine neue gewählt wird. Der Hook schickt nur die Nummer der Taste
//! weiter; Windows wirft langsame Hooks hinaus.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};

use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetMessageW, HC_ACTION, KBDLLHOOKSTRUCT, LLKHF_INJECTED, MSG, SetWindowsHookExW, WH_KEYBOARD_LL, WM_KEYDOWN,
    WM_SYSKEYDOWN,
};

use crate::guard;
use crate::focus::terminal_in_front;
use crate::types::{Error, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Key {
    pub vk: u32,
    pub down: bool,
}

const VK_ESCAPE: u32 = 0x1B;

/// Marke in `dwExtraInfo`: diese simulierte Taste zählt wie eine echte (Proben).
const DECK_INPUT_TAG: usize = 0x4445_434B;

/// Bleibt die Tastenwiederholung so lange aus, ist eine verschluckte Taste losgelassen
/// (ihr Loslassen ging verloren, etwa am Sperrbildschirm).
const REPEAT_GAP_MS: u64 = 1500;

static OUT: OnceLock<Sender<Key>> = OnceLock::new();
static RULES: Rules = Rules::new();
static TAKEN_AT: AtomicU64 = AtomicU64::new(0);

/// Was gerade verschluckt wird, und was davon noch unten ist.
struct Rules {
    recording: AtomicBool,
    choosing: AtomicBool,
    /// Sprechtaste, die im Terminal nicht ankommen soll; 0 = keine.
    own_key: AtomicU32,
    taken: [AtomicBool; 256],
}

/// Während einer Aufnahme gehört Esc im Terminal dem Deck: Claude Code bräche sonst seine
/// laufende Antwort ab.
pub fn set_recording(on: bool) {
    RULES.recording.store(on, Ordering::Relaxed);
}

/// Solange eine neue Sprechtaste gewählt wird, kommt kein Tastendruck irgendwo an.
pub fn set_choosing(on: bool) {
    RULES.choosing.store(on, Ordering::Relaxed);
}

/// `None` = die Sprechtaste wirkt auch im Terminal weiter (Strg, AltGr).
pub fn take_key(vk: Option<u32>) {
    RULES.own_key.store(vk.unwrap_or(0), Ordering::Relaxed);
}

/// Millisekunden seit Systemstart.
pub fn now_ms() -> u64 {
    // SAFETY: reine Abfrage.
    unsafe { GetTickCount64() }
}

/// Einmal je Prozess. ORPHEUS drückt beim Einfügen selbst Strg rechts, darum zählen
/// simulierte Tasten nur mit der Marke des Decks (Tests).
pub fn start() -> Result<Receiver<Key>> {
    guard::check("keyboard_hook")?;
    let (tx, rx) = channel();
    OUT.set(tx).map_err(|_| Error::Helper("läuft schon".into()))?;
    let (ready, ready_rx) = channel();
    std::thread::Builder::new()
        .name("sprechtaste-hook".into())
        .spawn(move || {
            // SAFETY: statische Hook-Prozedur dieses Moduls; der Thread pumpt Nachrichten.
            let hook = unsafe {
                let module = GetModuleHandleW(None).ok();
                SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook_proc), module.map(Into::into), 0)
            };
            let ok = hook.is_ok();
            let _ = ready.send(hook.map(|_| ()).map_err(|e| Error::win("SetWindowsHookExW", e)));
            let mut msg = MSG::default();
            // SAFETY: Standard-Nachrichtenschleife.
            while ok && unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {}
        })
        .map_err(|e| Error::Helper(e.to_string()))?;
    ready_rx.recv().map_err(|e| Error::Helper(e.to_string()))??;
    Ok(rx)
}

unsafe extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: bei HC_ACTION zeigt lparam auf ein gültiges KBDLLHOOKSTRUCT.
        let k = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        if counts(k.flags.0, k.dwExtraInfo)
            && let Some(out) = OUT.get()
        {
            let key = Key { vk: k.vkCode, down: matches!(wparam.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN) };
            let _ = out.send(key);
            if RULES.swallow(key, terminal_in_front) {
                if key.down {
                    TAKEN_AT.store(now_ms(), Ordering::Relaxed);
                }
                return LRESULT(1);
            }
        }
    }
    // SAFETY: Weitergabe an die nächste Hook-Stufe, unverändert.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

impl Rules {
    const fn new() -> Rules {
        Rules {
            recording: AtomicBool::new(false),
            choosing: AtomicBool::new(false),
            own_key: AtomicU32::new(0),
            taken: [const { AtomicBool::new(false) }; 256],
        }
    }

    /// Drücken, Wiederholen und Loslassen gehören zusammen: auch nach dem Ende der Aufnahme
    /// kommt von einer genommenen Taste nichts mehr an.
    fn swallow(&self, key: Key, terminal_in_front: impl Fn() -> bool) -> bool {
        let Some(taken) = self.taken.get(key.vk as usize) else { return false };
        if !key.down {
            return taken.swap(false, Ordering::Relaxed);
        }
        let recording = self.recording.load(Ordering::Relaxed);
        let own = key.vk != 0 && key.vk == self.own_key.load(Ordering::Relaxed);
        if self.choosing.load(Ordering::Relaxed)
            || (key.vk == VK_ESCAPE && recording && terminal_in_front())
            // Stoppen geht aus jedem Fenster.
            || (own && (recording || terminal_in_front()))
        {
            taken.store(true, Ordering::Relaxed);
        }
        taken.load(Ordering::Relaxed)
    }
}

fn counts(flags: u32, tag: usize) -> bool {
    flags & LLKHF_INJECTED.0 == 0 || tag == DECK_INPUT_TAG
}

/// Ist die Taste gerade wirklich unten? Von einer verschluckten weiß Windows nichts.
pub fn is_down(vk: u32) -> bool {
    if RULES.taken.get(vk as usize).is_some_and(|t| t.load(Ordering::Relaxed)) {
        return now_ms().saturating_sub(TAKEN_AT.load(Ordering::Relaxed)) < REPEAT_GAP_MS;
    }
    // SAFETY: reine Abfrage.
    unsafe { GetAsyncKeyState(vk as i32) as u16 & 0x8000 != 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    const F9: u32 = 0x78;

    fn down(vk: u32) -> Key {
        Key { vk, down: true }
    }

    fn up(vk: u32) -> Key {
        Key { vk, down: false }
    }

    #[test]
    fn escape_is_taken_whole_but_only_while_recording_in_a_terminal() {
        let r = Rules::new();
        assert!(!r.swallow(down(VK_ESCAPE), || true));
        assert!(!r.swallow(up(VK_ESCAPE), || true));
        r.recording.store(true, Ordering::Relaxed);
        assert!(!r.swallow(down(VK_ESCAPE), || false));
        assert!(!r.swallow(down(0x43), || true));
        assert!(r.swallow(down(VK_ESCAPE), || true));
        r.recording.store(false, Ordering::Relaxed);
        assert!(r.swallow(down(VK_ESCAPE), || true), "Tastenwiederholung nach dem Abbruch");
        assert!(r.swallow(up(VK_ESCAPE), || true));
        assert!(!r.swallow(down(VK_ESCAPE), || true));
    }

    #[test]
    fn the_own_key_never_reaches_a_terminal_but_stays_usable_elsewhere() {
        let r = Rules::new();
        assert!(!r.swallow(down(F9), || true));
        r.own_key.store(F9, Ordering::Relaxed);
        assert!(r.swallow(down(F9), || true) && r.swallow(up(F9), || true));
        assert!(!r.swallow(down(F9), || false));
        r.recording.store(true, Ordering::Relaxed);
        assert!(r.swallow(down(F9), || false), "stoppt aus jedem Fenster");
    }

    #[test]
    fn while_choosing_every_key_is_taken_but_not_the_release_of_an_earlier_press() {
        let r = Rules::new();
        assert!(!r.swallow(down(0x20), || false));
        r.choosing.store(true, Ordering::Relaxed);
        assert!(!r.swallow(up(0x20), || false), "die Leertaste, die den Knopf drückte");
        assert!(r.swallow(down(F9), || false));
        r.choosing.store(false, Ordering::Relaxed);
        assert!(r.swallow(up(F9), || false));
    }

    #[test]
    fn simulated_keys_of_other_programs_never_start_a_recording() {
        assert!(counts(0, 0));
        assert!(!counts(LLKHF_INJECTED.0, 0));
        assert!(counts(LLKHF_INJECTED.0, DECK_INPUT_TAG));
        assert_eq!(start().err(), Some(Error::Forbidden("keyboard_hook")));
    }
}
