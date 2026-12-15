//! Mehrere neue Agenten schnell hintereinander: der Fokus.

use deck_win::{Hwnd, Rect};

use crate::tests::rig;

#[test]
fn quick_clicks_focus_only_the_last_new_agent() {
    let mut r = rig();
    r.wt_block("C", "repo");
    r.deck.tick(100.0);
    for t in [100.0, 100.4, 100.8] {
        r.deck.create_agent("C", t);
    }
    r.wt_agent("C1", 51);
    r.desk.add_wt(Hwnd(51), "C1", Rect::new(0, 0, 800, 600), false);
    r.deck.tick(101.0);
    assert_ne!(r.deck.active_slot.as_deref(), Some("C1"), "der Fokus wartet auf den letzten Klick");
    for (slot, pid) in [("C2", 52), ("C3", 53)] {
        r.wt_agent(slot, pid);
        r.desk.add_wt(Hwnd(pid as isize), slot, Rect::new(0, 0, 800, 600), false);
    }
    r.deck.tick(101.4);
    assert_eq!(r.deck.active_slot.as_deref(), Some("C3"));
    assert_eq!(r.desk.focused().last(), Some(&Hwnd(53)));
    assert!(r.desk.focused().iter().all(|h| *h != Hwnd(51) && *h != Hwnd(52)), "kein Sprung zurück auf C1 oder C2");
}
