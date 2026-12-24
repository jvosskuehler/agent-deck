//! Standby-Ablage gegen Attrappen: was der Host mit geparkten Slots tut, der Rückweg bei
//! abgeschalteter Ablage, die Lage außerhalb der Monitore und der Schalter im
//! Einstellungsfenster. Zeiger-Takt und Ziehen hängen am `AppHandle` und laufen im
//! Messstand (`tools/probe/guest/standby.ps1`).

use std::collections::BTreeSet;

use deck_core::standby::{Parked, Side};
use deck_win::effects::Desktop;
use deck_win::{Hwnd, Rect};

use crate::standby_peek::offscreen;
use crate::standby_rescue::release_all;
use crate::testing::FakeDesktop;
use crate::tests::{Rig, rig};

const A1: Hwnd = Hwnd(31);
const A2: Hwnd = Hwnd(32);
const A3: Hwnd = Hwnd(33);

/// Block A mit drei Agenten, deren Fenster schon einmal gekachelt wurden.
fn three_tiled() -> Rig {
    let mut r = rig();
    r.wt_block("A", "repo");
    for (i, (slot, hwnd)) in [("A1", A1), ("A2", A2), ("A3", A3)].into_iter().enumerate() {
        r.wt_agent(slot, 4241 + i as u32);
        r.desk.add_wt(hwnd, slot, Rect::new(0, 0, 800, 600), false);
    }
    r.deck.wt.alive_slots();
    r
}

fn set(slots: &[&str]) -> BTreeSet<String> {
    slots.iter().map(|s| s.to_string()).collect()
}

/// Fenster, die seit `from` gelegt wurden.
fn placed_since(r: &Rig, from: usize) -> BTreeSet<Hwnd> {
    r.desk.placed()[from..].iter().map(|(h, _)| *h).collect()
}

/// Die Fenster in Lesereihenfolge (oben links zuerst) nach ihrer jeweils letzten Lage.
fn reading_order(r: &Rig, hwnds: &[Hwnd]) -> Vec<Hwnd> {
    let placed = r.desk.placed();
    let mut last: Vec<(Hwnd, Rect)> =
        hwnds.iter().map(|h| *placed.iter().rev().find(|(p, _)| p == h).expect("nie gelegt")).collect();
    last.sort_by_key(|(_, r)| (r.top, r.left));
    last.into_iter().map(|(h, _)| h).collect()
}

#[test]
fn a_parked_slot_is_left_out_when_the_rest_closes_ranks() {
    let mut r = three_tiled();
    let before = r.desk.placed().len();
    assert_eq!(placed_since(&r, 0), BTreeSet::from([A1, A2, A3]), "vorher lagen alle drei im Raster");
    r.deck.wt.set_parked(set(&["A2"]));
    r.deck.wt.alive_slots();
    assert_eq!(placed_since(&r, before), BTreeSet::from([A1, A3]), "nur die übrigen rücken zusammen");
}

#[test]
fn a_parked_slot_stays_untiled_even_while_its_window_is_visible() {
    // Vorschau und Ziehen zeigen das Fenster kurz (außerhalb der Monitore): auch die
    // Nachlege-Durchgänge der folgenden Sekunden dürfen es nicht zurück ins Raster holen.
    let mut r = three_tiled();
    r.deck.wt.set_parked(set(&["A2"]));
    let before = r.desk.placed().len();
    for _ in 0..8 {
        r.deck.wt.alive_slots();
    }
    assert!(placed_since(&r, before).contains(&A1), "die anderen wurden gekachelt");
    assert!(!placed_since(&r, before).contains(&A2), "das geparkte Fenster bleibt, wo es ist");
}

#[test]
fn a_slot_taken_back_lands_where_the_wanted_order_puts_it() {
    let mut r = three_tiled();
    r.deck.wt.set_parked(set(&["A2"]));
    r.deck.wt.alive_slots();
    r.deck.wt.set_parked(BTreeSet::new());
    r.deck.wt.retile_as("A", vec!["A3".into(), "A2".into(), "A1".into()]);
    let before = r.desk.placed().len();
    r.deck.wt.alive_slots();
    assert_eq!(placed_since(&r, before), BTreeSet::from([A1, A2, A3]), "alle drei liegen wieder im Raster");
    assert_eq!(reading_order(&r, &[A1, A2, A3]), vec![A3, A2, A1]);
}

#[test]
fn a_wanted_order_brings_nobody_into_the_grid_and_leaves_nobody_out() {
    // In der Reihenfolge steht ein Slot, der nicht lebt, und A1 fehlt darin: gekachelt
    // werden genau die lebenden, der Ungenannte hinten.
    let mut r = three_tiled();
    r.deck.wt.set_parked(set(&["A2"]));
    r.deck.wt.alive_slots();
    r.deck.wt.set_parked(BTreeSet::new());
    r.deck.wt.retile_as("A", vec!["A9".into(), "A2".into(), "A3".into()]);
    let before = r.desk.placed().len();
    r.deck.wt.alive_slots();
    assert_eq!(placed_since(&r, before), BTreeSet::from([A1, A2, A3]));
    assert_eq!(reading_order(&r, &[A1, A2, A3]), vec![A2, A3, A1]);
}

#[test]
fn with_the_shelf_switched_off_every_parked_window_is_shown_again_and_the_shelf_is_emptied() {
    deck_win::forbid_effects();
    let desk = FakeDesktop::default();
    desk.add_wt(A1, "A1", Rect::new(0, 0, 800, 600), false);
    desk.add_wt(A2, "A2", Rect::new(0, 0, 800, 600), false);
    desk.add_wt(A3, "A3", Rect::new(0, 0, 800, 600), false);
    desk.set_visible(A1, false).unwrap();
    desk.set_visible(A3, false).unwrap();
    let mut parked = Parked::default();
    parked.park("A1", Side::Left, 100.0);
    parked.park("A3", Side::Right, 200.0);
    // B7 steht noch in der Datei, sein Agent ist längst beendet.
    parked.park("B7", Side::Right, 300.0);
    parked.seen.insert("A3".into());

    assert_eq!(release_all(&desk, &mut parked), Some(2), "zwei Fenster gab es noch");
    assert_eq!(desk.visibility()[2..], [(A1, true), (A3, true)]);
    let visible: BTreeSet<Hwnd> = desk.class_windows("").into_iter().map(|w| w.hwnd).collect();
    assert_eq!(visible, BTreeSet::from([A1, A2, A3]));
    assert_eq!(parked, Parked::default(), "Listen, Zeiten und Gesehen-Merker sind leer");
}

#[test]
fn an_empty_shelf_is_left_alone_when_the_shelf_is_switched_off() {
    deck_win::forbid_effects();
    let desk = FakeDesktop::default();
    desk.add_wt(A1, "A1", Rect::new(0, 0, 800, 600), false);
    let mut parked = Parked::default();
    assert_eq!(release_all(&desk, &mut parked), None, "nichts zu speichern, nichts zu melden");
    assert!(desk.visibility().is_empty());
}

#[test]
fn the_hiding_place_lies_outside_every_monitor_and_keeps_the_window_size() {
    deck_win::forbid_effects();
    let desk = FakeDesktop::default();
    // Ein zweiter Monitor rechts oben und einer links: weder daneben noch darüber ist frei.
    desk.add_monitor(Rect::new(1920, -1440, 4480, 0), Rect::new(1920, -1440, 4480, -40), 1.25);
    desk.add_monitor(Rect::new(-1280, 0, 0, 1024), Rect::new(-1280, 0, 0, 984), 1.0);
    let r = offscreen(&desk, (1234, 777));
    assert_eq!((r.width(), r.height()), (1234, 777));
    for m in desk.monitors() {
        let apart = r.left >= m.rect.right || r.right <= m.rect.left || r.top >= m.rect.bottom || r.bottom <= m.rect.top;
        assert!(apart, "{r:?} ragt in {:?}", m.rect);
    }
}
