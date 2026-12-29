//! Ein Chat, der fertig wird, während sein Fenster schon vorn ist, kommt nie nach vorn
//! ([`crate::group_shadow::ShadowWatch::saw`]). Er gilt als gesehen, sobald dort jemand
//! tippt, klickt oder scrollt; die Maus nur zu bewegen reicht nicht.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use deck_win::Hwnd;

/// So lange bleibt das Grün mindestens stehen: wer beim Fertigwerden gerade tippt, sähe es
/// sonst nur aufblitzen.
const SHOWN_AT_LEAST: Duration = Duration::from_secs(1);

/// Das Fenster, auf das gerade gewartet wird; 0 = keins, dann prüft der Maus-Haken nichts.
static WAITING_FOR: AtomicIsize = AtomicIsize::new(0);
static MOUSE_USED: AtomicBool = AtomicBool::new(false);
static USED: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

/// Aus dem Maus-Haken: Klick oder Mausrad bei `at`.
pub fn on_mouse(at: (i32, i32)) {
    let hwnd = WAITING_FOR.load(Ordering::Relaxed);
    if hwnd != 0 && deck_win::mouse_hook::window_at(at).is_some_and(|h| h.raw() == hwnd) {
        MOUSE_USED.store(true, Ordering::Relaxed);
    }
}

/// Dem Takt des Decks melden, dass `slot` gesehen ist, und ihn gleich anstoßen.
pub fn report(slot: String) {
    USED.lock().unwrap_or_else(PoisonError::into_inner).insert(slot);
    crate::poll::wake();
}

/// Die gemeldeten Slots, jeder einmal.
pub fn take() -> BTreeSet<String> {
    std::mem::take(&mut *USED.lock().unwrap_or_else(PoisonError::into_inner))
}

/// Wartet auf die erste Eingabe im fertigen Chat vorn.
#[derive(Default)]
pub struct UseWatch {
    since: Option<(Hwnd, Instant)>,
    used: bool,
}

impl UseWatch {
    /// `front`: der fertige, noch ungesehene Chat vorn. `true`, sobald er benutzt wurde.
    pub fn look(&mut self, front: Option<Hwnd>) -> bool {
        if front.is_none() && self.since.is_none() {
            return false;
        }
        WAITING_FOR.store(front.map_or(0, |h| h.raw()), Ordering::Relaxed);
        let mouse = MOUSE_USED.swap(false, Ordering::Relaxed);
        let typed = deck_win::typed::typed();
        self.step(front, mouse || typed, Instant::now())
    }

    /// Was vor dem ersten Blick auf dieses Fenster eingegeben wurde, zählt nicht.
    fn step(&mut self, front: Option<Hwnd>, input: bool, now: Instant) -> bool {
        let since = match (front, self.since) {
            (Some(h), Some((old, at))) if h == old => at,
            _ => {
                self.since = front.map(|h| (h, now));
                self.used = false;
                return false;
            }
        };
        self.used |= input;
        self.used && now.duration_since(since) >= SHOWN_AT_LEAST
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: Option<Hwnd> = Some(Hwnd(11));
    const B: Option<Hwnd> = Some(Hwnd(12));

    #[test]
    fn a_chat_that_gets_done_in_front_stays_green_until_it_is_used() {
        let (mut w, t0) = (UseWatch::default(), Instant::now());
        let at = |s: u64| t0 + Duration::from_secs(s);
        assert!(!w.step(A, true, at(0)), "eine Eingabe von vorher zählt nicht");
        assert!(!w.step(A, false, at(60)));
        assert!(w.step(A, true, at(61)));
    }

    #[test]
    fn typing_while_it_gets_done_clears_it_only_after_the_green_was_shown() {
        let (mut w, t0) = (UseWatch::default(), Instant::now());
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        w.step(A, false, at(0));
        assert!(!w.step(A, true, at(100)));
        assert!(!w.step(A, false, at(900)));
        assert!(w.step(A, false, at(1000)), "die Eingabe ist nicht vergessen");
    }

    #[test]
    fn input_in_one_chat_never_counts_for_the_next() {
        let (mut w, t0) = (UseWatch::default(), Instant::now());
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        w.step(A, false, at(0));
        w.step(A, true, at(100));
        assert!(!w.step(B, true, at(2000)));
        assert!(!w.step(B, false, at(4000)));
        assert!(!w.step(None, true, at(4100)));
        assert!(!w.step(A, false, at(4200)), "wieder fertig: von vorn");
        assert!(!w.step(A, false, at(9000)));
    }
}
