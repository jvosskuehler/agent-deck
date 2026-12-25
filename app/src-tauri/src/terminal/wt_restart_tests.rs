//! Tests zu `wt_restart.rs`: Verstecken des neuen Fensters und Ablage im laufenden Neustart.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use deck_win::{Hwnd, Rect};

use super::{Entry, Restarts, follow_parking, hide_when_open};
use crate::testing::FakeDesktop;

#[test]
fn the_new_window_of_a_parked_agent_is_hidden_and_the_focus_goes_back() {
    let d = FakeDesktop::default();
    d.add_wt(Hwnd(7), "B4", Rect::new(0, 0, 800, 600), false);
    hide_when_open(&d, "B4", Some(Hwnd(99)), &|_| {}, &|| true);
    assert_eq!(d.visibility(), vec![(Hwnd(7), false)]);
    assert_eq!(d.focused(), vec![Hwnd(99)]);
}

#[test]
fn a_parked_window_that_windows_terminal_shows_once_more_while_opening_is_hidden_again() {
    let d = FakeDesktop::default();
    d.add_wt(Hwnd(7), "B4", Rect::new(0, 0, 800, 600), false);
    let pauses = std::cell::Cell::new(0);
    // Windows Terminal zeigt das Fenster beim Aufgehen ein zweites Mal, kurz nach dem Verstecken.
    let pause = |_| {
        pauses.set(pauses.get() + 1);
        if pauses.get() == 3 {
            d.show_by_other(Hwnd(7));
        }
    };
    hide_when_open(&d, "B4", Some(Hwnd(99)), &pause, &|| true);
    assert_eq!(d.visibility(), vec![(Hwnd(7), false), (Hwnd(7), false)], "wieder versteckt");
}

#[test]
fn a_window_taken_back_from_the_shelf_while_it_opened_is_not_hidden() {
    let d = FakeDesktop::default();
    d.add_wt(Hwnd(7), "B4", Rect::new(0, 0, 800, 600), false);
    hide_when_open(&d, "B4", Some(Hwnd(99)), &|_| {}, &|| false);
    assert!(d.visibility().is_empty());
    assert!(d.focused().is_empty());
}

#[test]
fn a_restart_follows_the_shelf_while_it_runs() {
    let mut restarts = Restarts::new();
    let parked = Arc::new(AtomicBool::new(true));
    let off = || Arc::new(AtomicBool::new(false));
    restarts.insert("B4".into(), Entry { old_pid: 1, since: 0.0, failed: off(), dropped: off(), parked: parked.clone(), order: Vec::new(), again: false });
    follow_parking(&restarts, &BTreeSet::new());
    assert!(!parked.load(Ordering::SeqCst), "zurückgeholt: das neue Fenster bleibt sichtbar");
    follow_parking(&restarts, &["B4".to_string()].into());
    assert!(parked.load(Ordering::SeqCst));
}
