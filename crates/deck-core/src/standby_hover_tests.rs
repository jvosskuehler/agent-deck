use super::*;

const WORK: Area = Area::new(0, 0, 1920, 1032);

fn parked(left: &[&str], right: &[&str]) -> Parked {
    let mut p = Parked::default();
    for s in left {
        p.park(s, Side::Left, 0.0);
    }
    for s in right {
        p.park(s, Side::Right, 0.0);
    }
    p
}

/// Den Zeiger von `t` an so lange auf `at` ruhen lassen, wie die Frist verlangt.
fn rest(prev: &Hover, p: &Parked, at: (i32, i32), t: f64) -> Hover {
    let h = hover_step(prev, p, WORK, 1.0, at, t);
    hover_step(&h, p, WORK, 1.0, at, t + DWELL_S + 0.001)
}

fn never_blinks(_: &str) -> bool {
    false
}

#[test]
fn the_marks_come_out_only_at_their_own_height() {
    let p = parked(&["A7", "A8"], &[]);
    let none = Hover::default();
    assert_eq!(rest(&none, &p, (5, 150), 0.0).near, None);
    assert_eq!(rest(&none, &p, (5, 500), 0.0).near, Some(Side::Left));
    assert_eq!(rest(&none, &p, (1915, 500), 0.0).near, None, "rechts liegt nichts");
}

#[test]
fn passing_over_the_edge_quicker_than_the_dwell_opens_nothing() {
    let p = parked(&["A7", "A8"], &[]);
    let mut h = Hover::default();
    // 180 ms lang die Kante hinunter, dann weg vom Rand.
    for i in 0..12 {
        h = hover_step(&h, &p, WORK, 1.0, (3, 440 + i * 12), f64::from(i) * 0.016);
        assert_eq!(h.near, None, "Takt {i}");
    }
    h = hover_step(&h, &p, WORK, 1.0, (400, 600), 0.2);
    assert_eq!(h, Hover::default());
}

#[test]
fn resting_at_the_edge_opens_after_the_dwell_with_the_card_of_the_mark_below() {
    let p = parked(&["A7", "A8"], &[]);
    let h = hover_step(&Hover::default(), &p, WORK, 1.0, (4, 490), 10.0);
    assert_eq!(h.near, None);
    let h = hover_step(&h, &p, WORK, 1.0, (5, 492), 10.0 + DWELL_S - 0.01);
    assert_eq!(h.near, None, "kurz vor der Frist noch zu");
    let h = hover_step(&h, &p, WORK, 1.0, (5, 492), 10.0 + DWELL_S + 0.001);
    assert_eq!(h.near, Some(Side::Left));
    assert_eq!(h.peek.as_deref(), Some("A7"));
}

#[test]
fn leaving_the_strip_starts_the_dwell_over() {
    let p = parked(&["A7"], &[]);
    let h = hover_step(&Hover::default(), &p, WORK, 1.0, (5, 516), 0.0);
    let h = hover_step(&h, &p, WORK, 1.0, (5, 516), 0.3);
    let h = hover_step(&h, &p, WORK, 1.0, (200, 516), 0.32);
    let h = hover_step(&h, &p, WORK, 1.0, (5, 516), 0.34);
    let h = hover_step(&h, &p, WORK, 1.0, (5, 516), 0.6);
    assert_eq!(h.near, None, "die Frist läuft seit 0,34 s neu");
    assert_eq!(hover_step(&h, &p, WORK, 1.0, (5, 516), 0.34 + DWELL_S + 0.001).near, Some(Side::Left));
}

#[test]
fn a_press_on_a_mark_opens_at_once_and_stays_open_under_the_pointer() {
    let p = parked(&[], &["A9"]);
    let h = Hover::opened(Side::Right, "A9");
    let h = hover_step(&h, &p, WORK, 1.0, (1916, 516), 0.0);
    assert_eq!((h.near, h.peek.as_deref()), (Some(Side::Right), Some("A9")));
}

#[test]
fn moving_down_the_marks_switches_the_card_and_the_chat_waits_for_the_card() {
    let p = parked(&["A7", "A8"], &[]);
    let h = rest(&Hover::default(), &p, (5, 490), 0.0);
    assert_eq!(h.peek.as_deref(), Some("A7"));
    assert!(!h.show);
    let h = hover_step(&h, &p, WORK, 1.0, (5, 540), 1.0);
    assert_eq!(h.peek.as_deref(), Some("A8"));
    let h = hover_step(&h, &p, WORK, 1.0, (200, 540), 1.1);
    assert_eq!(h.peek.as_deref(), Some("A8"));
    assert!(!h.show, "über die Karte hinweg erscheint noch nichts");
    let h = hover_step(&h, &p, WORK, 1.0, (210, 545), 3.1);
    assert!(!h.show, "auch langes Ruhen auf der Karte zeigt nur die Karte");
    let h = card_clicked(&h, Side::Left, "A8").expect("Klick auf die Karte");
    assert!(h.show, "ein Klick auf die Karte zeigt den Chat");
    let h = hover_step(&h, &p, WORK, 1.0, (700, 540), 3.5);
    assert!(h.show, "auch über der Vorschau bleibt er stehen");
    let h = hover_step(&h, &p, WORK, 1.0, (5, 490), 3.6);
    assert!(!h.show, "auf einer anderen Marke verschwindet er");
    assert_eq!(h.peek.as_deref(), Some("A7"));
}

#[test]
fn the_chat_stays_while_the_pointer_goes_between_its_card_and_its_own_mark() {
    let p = parked(&["A7", "A8"], &[]);
    let h = rest(&Hover::default(), &p, (5, 540), 0.0);
    let h = hover_step(&h, &p, WORK, 1.0, (200, 540), 1.0);
    let mut h = card_clicked(&h, Side::Left, "A8").expect("Klick auf die Karte");
    for (i, x) in [5, 40, 200, 8, 300].into_iter().enumerate() {
        h = hover_step(&h, &p, WORK, 1.0, (x, 540), 1.5 + i as f64 * 0.05);
        assert!(h.show && h.peek.as_deref() == Some("A8"), "bei x = {x}");
    }
}

#[test]
fn a_short_slip_out_of_reach_folds_nothing_in_a_longer_one_does() {
    let p = parked(&["A7"], &[]);
    let h = rest(&Hover::default(), &p, (5, 516), 0.0);
    let h = hover_step(&h, &p, WORK, 1.0, (200, 516), 0.6);
    let h = card_clicked(&h, Side::Left, "A7").expect("Klick auf die Karte");
    let h = hover_step(&h, &p, WORK, 1.0, (200, 516), 1.0);
    assert!(h.show);
    let out = hover_step(&h, &p, WORK, 1.0, (1400, 516), 1.1);
    assert_eq!((out.near, out.peek.as_deref(), out.show), (Some(Side::Left), Some("A7"), true), "Gnadenfrist");
    let back = hover_step(&out, &p, WORK, 1.0, (300, 516), 1.1 + LEAVE_S - 0.05);
    assert!(back.show && back.leaving.is_none(), "zurück, bevor die Frist um ist: nichts hat gezuckt");
    let out = hover_step(&back, &p, WORK, 1.0, (1400, 516), 2.0);
    assert_eq!(hover_step(&out, &p, WORK, 1.0, (1400, 516), 2.0 + LEAVE_S), Hover::default());
}

#[test]
fn the_stage_takes_clicks_over_open_marks_and_card_and_at_rest_only_on_the_visible_strip() {
    let p = parked(&["A7"], &[]);
    let h = rest(&Hover::default(), &p, (5, 516), 0.0);
    assert!(wants_clicks(&h, &p, WORK, 1.0, (5, 516), &never_blinks));
    assert!(wants_clicks(&h, &p, WORK, 1.0, (200, 516), &never_blinks));
    assert!(!wants_clicks(&h, &p, WORK, 1.0, (60, 900), &never_blinks));
    let rest = Hover::default();
    assert!(wants_clicks(&rest, &p, WORK, 1.0, (3, 516), &never_blinks), "auf dem Stück, das herausschaut");
    assert!(!wants_clicks(&rest, &p, WORK, 1.0, (8, 516), &never_blinks), "daneben gehört der Klick dem Fenster");
    assert!(wants_clicks(&rest, &p, WORK, 1.0, (8, 516), &|_| true), "eine blinkende Marke schaut weiter heraus");
    assert!(!wants_clicks(&rest, &p, WORK, 1.0, (3, 300), &never_blinks), "über der Spalte");
}

#[test]
fn everything_scales_with_the_monitor() {
    let p = parked(&["A7"], &[]);
    let work = Area::new(0, 0, 2880, 1548);
    let near = |x: i32| {
        let h = hover_step(&Hover::default(), &p, work, 1.5, (x, 774), 0.0);
        hover_step(&h, &p, work, 1.5, (x, 774), DWELL_S + 0.001).near
    };
    assert_eq!(near(30), Some(Side::Left));
    assert_eq!(near(40), None);
}

#[test]
fn after_a_chat_was_brought_back_the_side_stays_shut_until_the_pointer_left_the_strip() {
    let p = parked(&["A7", "A8"], &[]);
    let h = rest(&Hover::hushed(), &p, (5, 516), 0.0);
    let h = hover_step(&h, &p, WORK, 1.0, (5, 516), 2.0);
    assert_eq!(h.near, None, "der Zeiger ruht noch auf der Stelle des Doppelklicks");
    let h = hover_step(&h, &p, WORK, 1.0, (400, 516), 2.1);
    assert_eq!(h, Hover::default());
    assert_eq!(rest(&h, &p, (5, 516), 3.0).near, Some(Side::Left), "danach wieder wie immer");
}

#[test]
fn crossing_the_card_on_the_way_inwards_shows_no_chat_and_folds_in_soon() {
    let p = parked(&["A7"], &[]);
    let mut h = rest(&Hover::default(), &p, (5, 516), 0.0);
    for (i, x) in [60, 150, 250, 350, 450].into_iter().enumerate() {
        h = hover_step(&h, &p, WORK, 1.0, (x, 516), 1.0 + i as f64 * 0.03);
        assert!(!h.show, "bei x = {x}");
    }
    let h = hover_step(&h, &p, WORK, 1.0, (600, 516), 1.2);
    assert_eq!(hover_step(&h, &p, WORK, 1.0, (600, 516), 1.2 + LEAVE_S), Hover::default(), "ohne Vorschau reicht die Karte, nicht der halbe Bildschirm");
}

#[test]
fn with_one_side_open_a_press_on_the_other_sides_resting_mark_still_reaches_the_stage() {
    let p = parked(&["A7"], &["A9"]);
    let h = rest(&Hover::default(), &p, (1916, 516), 0.0);
    assert_eq!(h.near, Some(Side::Right));
    assert!(wants_clicks(&h, &p, WORK, 1.0, (2, 516), &never_blinks));
}

#[test]
fn over_a_window_of_the_deck_the_pointer_opens_nothing_and_an_open_side_folds_in_after_the_grace() {
    let p = parked(&["A7"], &[]);
    let h = hover_step(&Hover::default(), &p, WORK, 1.0, (5, 516), 0.0);
    assert_eq!(hover_away(&h, 1.0), Hover::default(), "das Panel liegt über dem Rand: keine Frist läuft");
    let open = rest(&Hover::default(), &p, (5, 516), 0.0);
    let away = hover_away(&open, 1.0);
    assert_eq!(away.near, Some(Side::Left));
    assert_eq!(hover_away(&away, 1.0 + LEAVE_S), Hover::default());
}

#[test]
fn a_second_single_click_on_the_same_card_changes_nothing_a_click_on_another_card_switches_the_chat() {
    let p = parked(&["A7", "A8"], &[]);
    let h = rest(&Hover::default(), &p, (5, 490), 0.0);
    let h = card_clicked(&h, Side::Left, "A7").expect("erster Klick");
    assert_eq!(card_clicked(&h, Side::Left, "A7"), None, "zweiter Klick auf dieselbe Karte");
    let h = hover_step(&h, &p, WORK, 1.0, (5, 540), 1.0);
    assert_eq!((h.peek.as_deref(), h.show), (Some("A8"), false), "andere Marke: andere Karte, noch ohne Chat");
    let h = card_clicked(&h, Side::Left, "A8").expect("Klick auf die andere Karte");
    assert_eq!((h.peek.as_deref(), h.show), (Some("A8"), true));
}

#[test]
fn a_click_on_a_card_of_a_shut_side_shows_nothing() {
    assert_eq!(card_clicked(&Hover::default(), Side::Left, "A7"), None);
    assert_eq!(card_clicked(&Hover::opened(Side::Right, "A9"), Side::Left, "A7"), None);
}

#[test]
fn the_chat_beside_the_card_goes_with_the_side() {
    let p = parked(&["A7"], &[]);
    let h = rest(&Hover::default(), &p, (5, 516), 0.0);
    let h = card_clicked(&h, Side::Left, "A7").expect("Klick auf die Karte");
    let out = hover_step(&h, &p, WORK, 1.0, (1400, 516), 1.0);
    assert_eq!(hover_step(&out, &p, WORK, 1.0, (1400, 516), 1.0 + LEAVE_S), Hover::default());
}

/// Seite mit A7 und A8 offen, Karte von A8 angeklickt, die Vorschau steht neben der Karte.
fn chat_open() -> (Parked, Hover) {
    let p = parked(&["A7", "A8"], &[]);
    let h = rest(&Hover::default(), &p, (5, 540), 0.0);
    let h = card_clicked(&h, Side::Left, "A8").expect("Klick auf die Karte");
    let mut h = hover_step(&h, &p, WORK, 1.0, (200, 540), 1.0);
    h.chat = Some(Area::new(389, 400, 869, 680));
    (p, h)
}

#[test]
fn leaving_card_and_chat_upwards_or_downwards_closes_the_chat_after_the_grace() {
    for (dir, y) in [("oben", 330), ("unten", 760)] {
        let (p, h) = chat_open();
        let out = hover_step(&h, &p, WORK, 1.0, (600, y), 2.0);
        assert!(out.show, "{dir}: Gnadenfrist");
        let out = hover_step(&out, &p, WORK, 1.0, (600, y), 2.0 + LEAVE_S);
        assert!(!out.show, "{dir}: der Chat ist zu");
        assert_eq!(out.chat, None);
    }
}

#[test]
fn an_open_side_does_not_keep_the_chat_when_the_pointer_left_it_near_the_edge() {
    let (p, h) = chat_open();
    let out = hover_step(&h, &p, WORK, 1.0, (60, 330), 2.0);
    let out = hover_step(&out, &p, WORK, 1.0, (60, 330), 2.0 + LEAVE_S);
    assert_eq!((out.near, out.show), (Some(Side::Left), false), "die Seite darf offen bleiben, der Chat nicht");
}

#[test]
fn going_between_card_and_chat_across_the_gap_keeps_the_chat() {
    let (p, mut h) = chat_open();
    for (i, x) in [200, 380, 395, 600, 384, 120, 700].into_iter().enumerate() {
        h = hover_step(&h, &p, WORK, 1.0, (x, 540), 2.0 + i as f64 * 0.2);
        assert!(h.show && h.leaving.is_none(), "bei x = {x}");
    }
}

#[test]
fn on_the_neighbours_mark_only_its_card_shows_and_the_old_chat_goes_at_once() {
    let (p, h) = chat_open();
    let h = hover_step(&h, &p, WORK, 1.0, (5, 490), 2.0);
    assert_eq!((h.peek.as_deref(), h.show, h.chat), (Some("A7"), false, None));
}
