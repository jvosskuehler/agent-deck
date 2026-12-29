use super::*;

/// Die Anordnung am Schreibtisch: 4K links, WQHD in der Mitte, Laptop rechts.
fn desk() -> Vec<Screen> {
    vec![
        ("D1".into(), (6400, 4, 8320, 1144), 1.25),
        ("D2".into(), (0, 0, 3840, 2088), 1.5),
        ("D3".into(), (3840, 3, 6400, 1403), 1.0),
    ]
}
fn laptop() -> Vec<Screen> {
    vec![("D1".into(), (0, 0, 1920, 1140), 1.25)]
}
fn at(rect: Rect) -> Place {
    Place { rect, shown: Shown::Open, flat: true }
}
fn layout(places: &[(&str, Place)]) -> Layout {
    Layout { places: places.iter().map(|(s, p)| (s.to_string(), *p)).collect(), front: true }
}
fn slots(names: &[&str]) -> Vec<String> {
    names.iter().map(|s| s.to_string()).collect()
}
fn spread() -> Layout {
    layout(&[("B1", at((2, 2, 1916, 2084))), ("B2", at((1922, 2, 1916, 2084))), ("B3", at((3842, 5, 2556, 1396)))])
}

/// Ein Gedächtnis, das `l` auf `screens` gemerkt hat; liefert die Uhr danach.
fn learned(m: &mut ScreenMemory, mut now: f64, screens: &[Screen], l: &Layout) -> f64 {
    for _ in 0..20 {
        now += 1.0;
        if m.look(now, screens) == Step::Measure {
            m.record(screens, l.clone());
        }
    }
    now
}

/// Weiterlaufen, bis gelegt werden soll.
fn until_arrange(m: &mut ScreenMemory, now: &mut f64, screens: &[Screen]) -> Option<(Layout, Layout)> {
    for _ in 0..20 {
        *now += 0.3;
        if let Step::Arrange { source, before } = m.look(*now, screens) {
            return Some((source, before));
        }
    }
    None
}

#[test]
fn switching_away_lays_all_open_chats_side_by_side_on_the_laptop() {
    let mut m = ScreenMemory::default();
    let mut now = learned(&mut m, 0.0, &desk(), &spread());
    let (source, before) = until_arrange(&mut m, &mut now, &laptop()).expect("nach der Ruhe wird gelegt");
    assert!(source.places.is_empty(), "keiner lag auf dem Laptop");
    let p = plan(&slots(&["B1", "B2", "B3"]), &[], &source, &before, &laptop());
    let cells: Vec<_> = p.iter().map(|(s, t)| (s.as_str(), *t)).collect();
    // 1920 Pixel bei 125 %: zwei nebeneinander, das dritte darunter.
    assert_eq!(
        cells,
        [
            ("B1", Target::Cell((0, 0, 960, 570), 1.25)),
            ("B2", Target::Cell((960, 0, 960, 570), 1.25)),
            ("B3", Target::Cell((0, 570, 960, 570), 1.25)),
        ]
    );
}

#[test]
fn switching_back_returns_every_chat_to_its_monitor_and_place() {
    let mut m = ScreenMemory::default();
    let now = learned(&mut m, 0.0, &desk(), &spread());
    let on_laptop = layout(&[("B1", at((0, 0, 960, 570))), ("B2", at((960, 0, 960, 570))), ("B3", at((0, 570, 960, 570)))]);
    let mut now = learned(&mut m, now, &laptop(), &on_laptop);
    let (source, before) = until_arrange(&mut m, &mut now, &desk()).unwrap();
    assert_eq!(source, spread());
    for (s, t) in plan(&slots(&["B1", "B2", "B3"]), &[], &source, &before, &desk()) {
        assert_eq!(t, Target::Back(spread().places[&s]), "{s}");
    }
}

#[test]
fn the_steps_in_between_neither_move_windows_nor_spoil_the_memory() {
    let mut m = ScreenMemory::default();
    let now = learned(&mut m, 0.0, &desk(), &spread());
    let mut now = learned(&mut m, now, &laptop(), &layout(&[("B1", at((0, 0, 1920, 1140)))]));
    // Rückkehr in Stufen: alle drei Monitore, aber noch mit falschen Flächen.
    let mut wrong = desk();
    wrong[1].1 = (0, 0, 2560, 1392);
    for screens in [&wrong, &desk(), &wrong] {
        now += 0.8;
        assert_eq!(m.look(now, screens), Step::Nothing);
        assert!(!m.record(screens, layout(&[("B1", at((5, 5, 5, 5)))])));
    }
    let (source, _) = until_arrange(&mut m, &mut now, &desk()).unwrap();
    assert_eq!(source, spread());
}

#[test]
fn a_monitor_that_returns_too_small_and_is_corrected_later_still_brings_the_places_back() {
    let mut m = ScreenMemory::default();
    let now = learned(&mut m, 0.0, &desk(), &spread());
    let mut now = learned(&mut m, now, &laptop(), &layout(&[("B1", at((0, 0, 1920, 1140)))]));
    let mut small = desk();
    small[1].1 = (0, 0, 1920, 1032);
    assert_eq!(until_arrange(&mut m, &mut now, &small), None, "unbekannter Satz mit mehr Monitoren");
    now += 0.3;
    assert_eq!(m.look(now, &desk()), Step::Retile);
    assert_eq!(until_arrange(&mut m, &mut now, &desk()).unwrap().0, spread());
}

#[test]
fn a_blink_shorter_than_the_calm_time_restores_the_places_too() {
    let mut m = ScreenMemory::default();
    let mut now = learned(&mut m, 0.0, &desk(), &spread());
    now += 0.3;
    assert_eq!(m.look(now, &laptop()), Step::Nothing);
    assert_eq!(until_arrange(&mut m, &mut now, &desk()).unwrap().0, spread());
}

#[test]
fn places_are_not_learned_right_after_a_switch() {
    let mut m = ScreenMemory::default();
    let mut now = learned(&mut m, 0.0, &desk(), &spread());
    until_arrange(&mut m, &mut now, &laptop()).unwrap();
    let start = now;
    while now < start + QUIET_S - 0.5 {
        now += 0.3;
        assert_eq!(m.look(now, &laptop()), Step::Nothing);
    }
}

#[test]
fn a_closed_and_a_new_chat_retile_only_their_monitor_in_the_old_order() {
    // B1 ist zu, B4 neu: der 4K wird neu gekachelt, B3 liegt unverändert auf dem mittleren.
    let before = layout(&[("B2", at((0, 0, 960, 1140))), ("B3", at((960, 0, 960, 570))), ("B4", at((960, 570, 960, 570)))]);
    let p: BTreeMap<_, _> = plan(&slots(&["B2", "B3", "B4"]), &[], &spread(), &before, &desk()).into_iter().collect();
    assert_eq!(p["B3"], Target::Back(spread().places["B3"]));
    assert_eq!(p["B2"], Target::Cell((0, 0, 1920, 2088), 1.5));
    assert_eq!(p["B4"], Target::Cell((1920, 0, 1920, 2088), 1.5));
}

#[test]
fn a_maximized_chat_comes_back_maximized_and_minimized_ones_leave_no_hole() {
    let mut known = spread();
    known.places.get_mut("B1").unwrap().shown = Shown::Maximized;
    known.places.get_mut("B2").unwrap().shown = Shown::Minimized;
    let p: BTreeMap<_, _> = plan(&slots(&["B1", "B3"]), &[], &known, &known, &desk()).into_iter().collect();
    assert_eq!(p["B1"], Target::Back(known.places["B1"]));
    assert_eq!(p.len(), 2);
}

#[test]
fn a_new_resolution_without_a_switch_retiles_at_once() {
    let mut m = ScreenMemory::default();
    let now = learned(&mut m, 0.0, &laptop(), &layout(&[("B1", at((0, 0, 960, 570)))]));
    let mut bigger = laptop();
    bigger[0].1 = (0, 0, 2560, 1400);
    assert_eq!(m.look(now + 0.3, &bigger), Step::Retile);
}

#[test]
fn the_memory_survives_a_restart_of_the_deck() {
    let mut m = ScreenMemory::default();
    learned(&mut m, 0.0, &desk(), &spread());
    let mut again = ScreenMemory::load(Some(&m.to_json()));
    let mut now = learned(&mut again, 0.0, &laptop(), &layout(&[("B1", at((0, 0, 1920, 1140)))]));
    assert_eq!(until_arrange(&mut again, &mut now, &desk()).unwrap().0, spread());
    assert!(ScreenMemory::load(Some(&serde_json::json!({"sets": 3}))).known.is_empty(), "kaputte Datei");
}

#[test]
fn a_chat_at_the_top_left_of_the_big_monitor_did_not_lie_on_the_laptop() {
    // Beide beginnen bei 0,0, sobald der große weg ist.
    let mut m = ScreenMemory::default();
    let l = layout(&[("B1", at((2, 2, 1916, 1040)))]);
    let mut now = learned(&mut m, 0.0, &desk(), &l);
    let (source, before) = until_arrange(&mut m, &mut now, &laptop()).unwrap();
    let p = plan(&slots(&["B1"]), &[], &source, &before, &laptop());
    assert_eq!(p, [("B1".to_string(), Target::Cell((0, 0, 1920, 1140), 1.25))]);
}

#[test]
fn a_chat_already_on_the_laptop_keeps_its_place_there() {
    let mut m = ScreenMemory::default();
    let l = layout(&[("B1", at((6500, 104, 900, 700)))]);
    let mut now = learned(&mut m, 0.0, &desk(), &l);
    let (source, before) = until_arrange(&mut m, &mut now, &laptop()).unwrap();
    let p = plan(&slots(&["B1"]), &[], &source, &before, &laptop());
    assert_eq!(p, [("B1".to_string(), Target::Back(at((100, 100, 900, 700))))]);
}

#[test]
fn a_chat_hidden_on_the_laptop_keeps_its_place_free_and_remembered_at_the_desk() {
    let mut m = ScreenMemory::default();
    let now = learned(&mut m, 0.0, &desk(), &spread());
    let mut on_laptop = layout(&[("B1", at((0, 0, 960, 570))), ("B2", at((960, 0, 960, 570))), ("B3", at((0, 570, 960, 570)))]);
    on_laptop.places.get_mut("B2").unwrap().shown = Shown::Minimized;
    let mut now = learned(&mut m, now, &laptop(), &on_laptop);
    let (source, before) = until_arrange(&mut m, &mut now, &desk()).unwrap();
    let p: BTreeMap<_, _> = plan(&slots(&["B1", "B3"]), &slots(&["B2"]), &source, &before, &desk()).into_iter().collect();
    assert_eq!(p["B1"], Target::Back(spread().places["B1"]), "rückt nicht in die Lücke");
    // Am Schreibtisch meldet Windows für B2 noch den Platz vom Laptop.
    let mut at_desk = spread();
    at_desk.places.insert("B2".into(), on_laptop.places["B2"]);
    let mut now = learned(&mut m, now, &desk(), &at_desk);
    until_arrange(&mut m, &mut now, &laptop()).unwrap();
    let (source, _) = until_arrange(&mut m, &mut now, &desk()).unwrap();
    assert_eq!(source.places["B2"].rect, spread().places["B2"].rect);
}
