//! Agentenfenster behalten ihren Namen.
//!
//! Lädt Windows Terminal seine Einstellungen neu, heißt ein Fenster danach manchmal wie das
//! Profil statt wie sein Slot (gesehen mit 1.18). Das Deck erkennt seine Fenster am Titel.
//! Darum merkt sich jedes Fenster seinen Slot in einer Fenstereigenschaft: sie übersteht
//! einen Neustart des Decks und verschwindet mit dem Fenster.

use windows::Win32::Foundation::{HANDLE, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{GetPropW, SMTO_ABORTIFHUNG, SendMessageTimeoutW, SetPropW, WM_SETTEXT};
use windows::core::{HSTRING, PCWSTR, w};

use crate::guard;
use crate::types::Hwnd;
use crate::window::{WT_WINDOW_CLASS, class_of, title_of, top_level_windows};

const MARK: PCWSTR = w!("AgentDeckSlot");
/// Ein hängendes Terminal hält das Deck nicht auf.
const TIMEOUT_MS: u32 = 200;

#[derive(Debug, PartialEq)]
enum Step {
    Leave,
    Mark(usize),
    Rename(String),
}

/// Der Name als Zahl: so passt er ohne Speicher im fremden Prozess in die Eigenschaft.
fn pack(name: &str) -> Option<usize> {
    let mut b = [0u8; size_of::<usize>()];
    b.get_mut(..name.len())?.copy_from_slice(name.as_bytes());
    Some(usize::from_le_bytes(b)).filter(|n| *n != 0)
}

fn unpack(mark: usize) -> Option<String> {
    let b = mark.to_le_bytes();
    let end = b.iter().position(|c| *c == 0).unwrap_or(b.len());
    String::from_utf8(b[..end].to_vec()).ok()
}

fn step(title: &str, mark: usize, profile: &str, is_slot: fn(&str) -> bool) -> Step {
    if is_slot(title) {
        return match pack(title) {
            Some(m) if m != mark => Step::Mark(m),
            _ => Step::Leave,
        };
    }
    // Nur der Profilname: jeder andere Titel gehört einem weiteren Tab des Nutzers.
    match unpack(mark).filter(|n| title == profile && is_slot(n)) {
        Some(n) => Step::Rename(n),
        None => Step::Leave,
    }
}

/// Namen aller Agentenfenster merken und zurückgeben, was Windows Terminal umbenannt hat,
/// auch versteckten. Liefert die Slots, deren Fenster wieder richtig heißen.
pub fn keep_names(profile: &str, is_slot: fn(&str) -> bool) -> Vec<String> {
    let mut renamed = Vec::new();
    if guard::effects_forbidden() {
        return renamed;
    }
    for h in top_level_windows().into_iter().filter(|&h| class_of(h) == WT_WINDOW_CLASS) {
        // SAFETY: Handles als Werte, der Text lebt bis nach dem synchronen Aufruf.
        unsafe {
            match step(&title_of(h), GetPropW(h.h(), MARK).0 as usize, profile, is_slot) {
                Step::Leave => {}
                Step::Mark(m) => {
                    let _ = SetPropW(h.h(), MARK, Some(HANDLE(m as *mut _)));
                }
                Step::Rename(name) => {
                    if set_title(h, &name) {
                        renamed.push(name);
                    }
                }
            }
        }
    }
    renamed
}

fn set_title(h: Hwnd, name: &str) -> bool {
    let text = HSTRING::from(name);
    // SAFETY: WM_SETTEXT überträgt Windows selbst in den anderen Prozess; `text` lebt so lange.
    let sent = unsafe { SendMessageTimeoutW(h.h(), WM_SETTEXT, WPARAM(0), LPARAM(text.as_ptr() as isize), SMTO_ABORTIFHUNG, TIMEOUT_MS, None) };
    sent.0 != 0 && title_of(h) == name
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slot(s: &str) -> bool {
        s.len() > 1 && s.starts_with('A') && s[1..].chars().all(|c| c.is_ascii_digit())
    }

    #[test]
    fn a_window_named_like_the_profile_gets_the_name_it_had() {
        let Step::Mark(m) = step("A12", 0, "Agent Deck", slot) else { panic!("Name nicht gemerkt") };
        assert_eq!(step("A12", m, "Agent Deck", slot), Step::Leave);
        assert_eq!(step("Agent Deck", m, "Agent Deck", slot), Step::Rename("A12".into()));
    }

    #[test]
    fn other_tabs_and_windows_the_deck_never_named_stay_as_they_are() {
        let m = pack("A1").unwrap();
        assert_eq!(step("PowerShell", m, "Agent Deck", slot), Step::Leave);
        assert_eq!(step("Agent Deck", 0, "Agent Deck", slot), Step::Leave);
        assert_eq!(pack("A12345678"), None, "zu lang für die Eigenschaft");
    }
}
