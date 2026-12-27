//! Kacheln der Agentenfenster gegen Attrappen: Nachlegen nach einem Wechsel im Raster.

use deck_win::{Hwnd, Rect};

use crate::tests::rig;

#[test]
fn a_new_window_is_placed_again_after_it_settled_and_then_left_alone() {
    let mut r = rig();
    r.wt_block("A", "repo");
    r.wt_agent("A1", 4242);
    r.desk.add_wt(Hwnd(31), "A1", Rect::new(0, 0, 800, 600), false);
    let placed = |r: &crate::tests::Rig| r.desk.placed().iter().filter(|(h, _)| *h == Hwnd(31)).count();
    r.deck.wt.terminals("A");
    let first = placed(&r);
    assert!(first > 0, "gleich beim Auftauchen gekachelt");
    let target = r.desk.placed().last().unwrap().1;
    // Jede Abfrage ist eine Sekunde später (Uhr des Rigs): die Nachlege-Durchgänge kommen.
    for _ in 0..6 {
        r.deck.wt.terminals("A");
    }
    let settled = placed(&r);
    // Die Uhr teilen sich alle Tests: laufen andere parallel, springt sie weiter, und
    // beide Durchgänge können im selben Blick fällig werden.
    assert!((first + 1..=first + 2).contains(&settled), "nachgelegt: {first} → {settled}");
    assert!(r.desk.placed().iter().filter(|(h, _)| *h == Hwnd(31)).all(|(_, t)| *t == target), "immer dieselbe Kachel");
    for _ in 0..10 {
        r.deck.wt.terminals("A");
    }
    assert_eq!(placed(&r), settled, "danach Ruhe");
}

#[test]
fn a_new_resolution_retiles_the_block_on_the_same_monitor() {
    let mut r = rig();
    r.wt_block("A", "repo");
    r.wt_agent("A1", 4242);
    r.wt_agent("A2", 4243);
    r.desk.add_wt(Hwnd(31), "A1", Rect::new(2, 2, 958, 1038), false);
    r.desk.add_wt(Hwnd(32), "A2", Rect::new(962, 2, 1918, 1038), false);
    for _ in 0..8 {
        r.deck.wt.terminals("A");
    }
    let before = r.desk.placed().len();
    r.desk.resize_primary(Rect::new(0, 0, 2560, 1440), Rect::new(0, 0, 2560, 1400));
    r.deck.wt.terminals("A");
    let placed = r.desk.placed();
    assert!(placed.len() > before, "nachgekachelt");
    let a2 = placed.iter().rev().find(|(h, _)| *h == Hwnd(32)).unwrap().1;
    assert_eq!(a2.right, 2558, "die zweite Kachel reicht bis an den neuen Rand (Ring frei)");
}

#[test]
fn a_maximized_agent_keeps_its_place_when_the_block_is_retiled() {
    let mut r = rig();
    r.wt_block("A", "repo");
    for (n, slot) in ["A1", "A2", "A3"].iter().enumerate() {
        r.wt_agent(slot, 4242 + n as u32);
    }
    r.desk.add_wt(Hwnd(31), "A1", Rect::new(2, 2, 638, 1038), false);
    r.desk.add_wt(Hwnd(32), "A2", Rect::new(642, 2, 1278, 1038), false);
    r.desk.add_wt(Hwnd(33), "A3", Rect::new(1282, 2, 1918, 1038), false);
    for _ in 0..8 {
        r.deck.wt.terminals("A");
    }
    r.desk.set_foreground(Hwnd(33), "A3", deck_core::wt::WINDOW_CLASS);
    r.deck.toggle_fullscreen();
    assert_eq!(r.desk.maximized(), vec![Hwnd(33)]);

    r.wt_agent("A4", 4250);
    r.desk.add_wt(Hwnd(34), "A4", Rect::new(100, 100, 900, 700), false);
    r.deck.wt.terminals("A");
    let placed = r.desk.placed();
    let last = |h: isize| placed.iter().rev().find(|(x, _)| *x == Hwnd(h)).unwrap().1;
    assert_eq!((last(33).left, last(33).top), (2, 522), "A3 bleibt der dritte, auch aus dem Vollbild");
}

#[test]
fn a_reordered_block_reports_the_new_order_in_its_old_rows_before_the_windows_moved() {
    fn still() -> f64 {
        1_000.0
    }
    let mut r = rig();
    r.wt_block("A", "repo");
    for (n, slot) in ["A1", "A2", "A3"].iter().enumerate() {
        r.wt_agent(slot, 4242 + n as u32);
    }
    r.desk.add_wt(Hwnd(31), "A1", Rect::new(2, 2, 958, 518), false);
    r.desk.add_wt(Hwnd(32), "A2", Rect::new(962, 2, 1918, 518), false);
    r.desk.add_wt(Hwnd(33), "A3", Rect::new(2, 522, 958, 1038), false);
    let mut host = crate::wt_host::WtHost::new(r.deck.wt.setup_for_tests(), r.deck.wt.effects_for_tests(), crate::worker::Worker::inline(), still);
    let v = |s: &[&str]| s.iter().map(|x| x.to_string()).collect::<Vec<String>>();
    assert_eq!(host.screen_rows("A").0, [v(&["A1", "A2"]), v(&["A3"])]);
    // Die Attrappe legt keine Fenster wirklich um: gemessen läge alles noch wie vorher,
    // mitten im echten Umlegen stünden zwei Fenster in einer Kachel.
    host.retile_in("A", &v(&["A1", "A3", "A2"]));
    assert_eq!(host.screen_rows("A").0, [v(&["A1", "A3"]), v(&["A2"])]);
}

#[test]
fn a_chat_moved_in_the_grid_reorders_cards_and_windows_like_the_panel_does() {
    fn still() -> f64 {
        1_000.0
    }
    let mut r = rig();
    // Stehende Uhr: die gemeldeten Reihen gelten, bis die Fenster neu vermessen werden.
    r.deck.wt = crate::wt_host::WtHost::new(r.deck.wt.setup_for_tests(), r.deck.wt.effects_for_tests(), crate::worker::Worker::inline(), still);
    r.wt_block("A", "repo");
    for (n, slot) in ["A1", "A2", "A3", "A7"].iter().enumerate() {
        r.wt_agent(slot, 4242 + n as u32);
    }
    // A7 liegt in der Ablage: lebt, hat aber kein sichtbares Fenster.
    r.desk.add_wt(Hwnd(31), "A1", Rect::new(2, 2, 638, 1038), false);
    r.desk.add_wt(Hwnd(32), "A2", Rect::new(642, 2, 1278, 1038), false);
    r.desk.add_wt(Hwnd(33), "A3", Rect::new(1282, 2, 1918, 1038), false);
    let v = |s: &[&str]| s.iter().map(|x| x.to_string()).collect::<Vec<String>>();
    r.deck.store.order.insert("A".into(), v(&["A1", "A7", "A2", "A3"]));
    r.deck.move_in_grid("A", &v(&["A3", "A1", "A2"]), vec![v(&["A3", "A1", "A2"])]);
    assert_eq!(r.deck.store.order.get("A"), Some(&v(&["A3", "A1", "A2", "A7"])), "weggelegte bleiben hinten");
    assert_eq!(r.deck.wt.screen_rows("A").0, [v(&["A3", "A1", "A2"])], "Panel sieht gleich die neuen Reihen");
    let left = |h: isize| r.desk.placed().iter().rev().find(|(w, _)| *w == Hwnd(h)).map(|(_, t)| t.left).unwrap();
    assert!(left(33) < left(31) && left(31) < left(32), "Fenster folgen der neuen Reihenfolge");
}
