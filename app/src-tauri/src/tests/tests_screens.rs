//! Monitorwechsel (KVM) gegen Attrappen: wohin die Agentenfenster danach kommen.

use deck_win::{Hwnd, Rect};

use crate::tests::{Rig, rig};

const LEFT: Rect = Rect::new(2, 2, 958, 1038);
const FAR: Rect = Rect::new(1922, 2, 4318, 1158);

/// Zwei Chats, A1 auf dem Laptop, A2 auf dem zweiten Monitor, Lage schon gemerkt.
fn two_monitors() -> Rig {
    let mut r = rig();
    r.desk.add_monitor(Rect::new(1920, 0, 4320, 1200), Rect::new(1920, 0, 4320, 1160), 1.0);
    r.wt_block("A", "repo");
    r.wt_agent("A1", 4242);
    r.wt_agent("A2", 4243);
    r.desk.add_wt(Hwnd(31), "A1", LEFT, false);
    r.desk.add_wt(Hwnd(32), "A2", FAR, false);
    look(&mut r, 15);
    r
}

/// Der Host sieht `n`-mal hin, jedes Mal mindestens eine Sekunde später.
fn look(r: &mut Rig, n: usize) {
    for _ in 0..n {
        r.deck.wt.terminals("A");
    }
}

fn unplug(r: &mut Rig) {
    r.desk.drop_monitor();
    // Windows minimiert, was auf dem weggefallenen Monitor lag.
    use deck_win::effects::Desktop;
    r.desk.minimize(Hwnd(32)).unwrap();
}

fn last(r: &Rig, h: Hwnd) -> Option<Rect> {
    r.desk.placed().iter().rev().find(|(w, _)| *w == h).map(|(_, t)| *t)
}

#[test]
fn chats_of_a_vanished_monitor_join_the_grid_on_the_remaining_one_and_return_later() {
    let mut r = two_monitors();
    unplug(&mut r);
    look(&mut r, 6);
    assert_eq!(r.desk.restored(), [Hwnd(32)], "Windows hatte es minimiert");
    assert_eq!(last(&r, Hwnd(31)), Some(LEFT));
    assert_eq!(last(&r, Hwnd(32)), Some(Rect::new(962, 2, 1918, 1038)));
    r.desk.move_wt(Hwnd(32), Rect::new(962, 2, 1918, 1038));
    look(&mut r, 15);

    r.desk.add_monitor(Rect::new(1920, 0, 4320, 1200), Rect::new(1920, 0, 4320, 1160), 1.0);
    look(&mut r, 6);
    assert_eq!(last(&r, Hwnd(32)), Some(FAR));
    assert!(r.desk.focused().is_empty(), "die Tastatur bleibt, wo sie war");
}

#[test]
fn a_chat_the_user_minimized_before_the_switch_stays_minimized() {
    use deck_win::effects::Desktop;
    let mut r = two_monitors();
    r.desk.minimize(Hwnd(32)).unwrap();
    look(&mut r, 10);
    r.desk.drop_monitor();
    look(&mut r, 6);
    assert!(r.desk.restored().is_empty());
}

#[test]
fn chats_behind_another_window_are_placed_but_not_raised() {
    let mut r = two_monitors();
    r.desk.set_foreground(Hwnd(500), "Editor", "Notepad");
    look(&mut r, 10);
    unplug(&mut r);
    look(&mut r, 6);
    assert_eq!(last(&r, Hwnd(32)), Some(Rect::new(962, 2, 1918, 1038)));
    assert!(r.desk.raised().is_empty());
}
