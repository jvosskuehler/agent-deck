//! Die Lage der Kontenliste: unter dem Panel, sonst über der Leiste, nie außerhalb der
//! Arbeitsfläche, auf jedem Monitor und bei jeder Skalierung.

use super::*;

const WORK: Area = Area::new(0, 0, 1920, 1040);
const SIZES: Sizes = Sizes { list_width: 372.0, list_height: 190.0, tip_width: 260.0, tip_height: 150.0 };

fn rect(x: i32, y: i32, width: i32, height: i32) -> ScreenRect {
    ScreenRect { x, y, width, height }
}

/// Ein Panel der Größe 850 × 300 an (x, y): Leiste 36 hoch am unteren Rand, Knopf darin.
fn panel_at(x: i32, y: i32, k: f64) -> Anchors {
    let s = |v: f64| (v * k).round() as i32;
    let (w, h) = (s(850.0), s(300.0));
    Anchors {
        button: rect(x + s(14.0), y + h - s(31.0), s(90.0), s(26.0)),
        bar: rect(x + s(14.0), y + h - s(36.0), w - s(28.0), s(36.0)),
        panel: rect(x, y, w, h),
    }
}

#[test]
fn docked_at_the_top_the_list_hangs_under_the_panel_at_the_button() {
    let a = panel_at(500, 0, 1.0);
    let p = place(a, SIZES, WORK, 1.0);
    assert_eq!(p.layout, AccountListLayout { above: false, tip_left: false });
    assert_eq!((p.card.left, p.card.top), (514, 306), "linke Kante des Knopfs, 6 unter dem Panel");
    assert_eq!((p.card.width(), p.card.height()), (372, 190));
}

#[test]
fn the_window_carries_room_for_the_shadow_and_the_details_around_the_list() {
    let p = place(panel_at(500, 0, 1.0), SIZES, WORK, 1.0);
    assert_eq!((p.window.left, p.window.top), (514 - 18, 306 - 8));
    assert_eq!(p.window.width(), 18 + 372 + 6 + 260 + 18);
    assert_eq!(p.window.height(), 8 + 190 + 30);
}

#[test]
fn docked_at_the_bottom_the_list_stands_above_the_bar() {
    let a = panel_at(500, 740, 1.0);
    let p = place(a, SIZES, WORK, 1.0);
    assert!(p.layout.above);
    assert_eq!(p.card.bottom, a.bar.y - 6);
    assert_eq!(p.card.left, a.button.x);
}

#[test]
fn a_floating_panel_low_on_the_monitor_opens_the_list_upward() {
    let fits = place(panel_at(300, 500, 1.0), SIZES, WORK, 1.0);
    assert!(!fits.layout.above, "800 + 6 + 190 passt noch");
    let low = place(panel_at(300, 560, 1.0), SIZES, WORK, 1.0);
    assert!(low.layout.above);
}

#[test]
fn details_taller_than_the_list_count_for_the_room_below() {
    let tall = Sizes { tip_height: 260.0, ..SIZES };
    let p = place(panel_at(300, 480, 1.0), tall, WORK, 1.0);
    assert!(p.layout.above, "780 + 6 + 260 passt nicht mehr");
    assert_eq!(p.card.bottom, 480 + 300 - 36 - 6, "die Liste liegt unten an, die Einzelheiten ragen nach oben");
    assert_eq!(p.window.height(), 8 + 260 + 30);
}

#[test]
fn docked_right_the_details_go_to_the_left_of_the_list() {
    // Panel am rechten Rand: rechts neben der Liste ist kein Platz mehr.
    let a = panel_at(1920 - 450, 100, 1.0);
    let p = place(a, SIZES, WORK, 1.0);
    assert!(p.layout.tip_left);
    assert_eq!(p.card.left, a.button.x);
    assert_eq!(p.window.left, a.button.x - 18 - 260 - 6);
}

#[test]
fn the_list_never_leaves_the_work_area_sideways() {
    let p = place(panel_at(1800, 0, 1.0), SIZES, WORK, 1.0);
    assert_eq!(p.card.right, 1920 - 6);
    let left = place(panel_at(-40, 0, 1.0), SIZES, WORK, 1.0);
    assert_eq!(left.card.left, 6);
}

#[test]
fn on_a_narrow_monitor_the_list_moves_left_until_the_details_fit_beside_it() {
    let narrow = Area::new(0, 0, 800, 1040);
    let p = place(panel_at(200, 0, 1.0), SIZES, narrow, 1.0);
    assert!(!p.layout.tip_left);
    assert_eq!(p.card.left, 800 - 6 - 260 - 6 - 372);
}

#[test]
fn without_details_the_window_is_just_the_list_and_its_shadow() {
    let none = Sizes { tip_width: 0.0, tip_height: 0.0, ..SIZES };
    let p = place(panel_at(1500, 0, 1.0), none, WORK, 1.0);
    assert!(!p.layout.tip_left);
    assert_eq!(p.window.width(), 18 + 372 + 18);
}

#[test]
fn at_125_percent_every_measure_scales_with_the_monitor() {
    let a = panel_at(500, 0, 1.25);
    let p = place(a, SIZES, WORK, 1.25);
    assert_eq!((p.card.left, p.card.top), (a.button.x, 375 + 8));
    assert_eq!((p.card.width(), p.card.height()), (465, 238));
    assert_eq!(p.window.left, a.button.x - 23);
}

#[test]
fn the_zoom_of_the_panel_scales_the_list_like_the_monitor_does() {
    let p = place(panel_at(500, 0, 1.0), SIZES, WORK, 1.25 * 0.8);
    assert_eq!(p.card.width(), 372);
}

#[test]
fn on_a_second_monitor_the_list_stays_on_that_monitor() {
    let second = Area::new(1920, -200, 3840, 840);
    let top = place(panel_at(3600, -200, 1.0), SIZES, second, 1.0);
    assert_eq!(top.card.right, 3840 - 6);
    assert_eq!(top.card.top, 100 + 6);
    assert!(top.layout.tip_left);
    let bottom = place(panel_at(2000, 540, 1.0), SIZES, second, 1.0);
    assert!(bottom.layout.above);
    assert!(bottom.card.top >= -200 + 6);
}

#[test]
fn docked_left_the_list_opens_under_the_panel_when_the_monitor_has_room() {
    let p = place(panel_at(0, 300, 1.0), SIZES, WORK, 1.0);
    assert!(!p.layout.above);
    assert_eq!(p.card.left, 14);
}

#[test]
fn on_a_monitor_too_low_for_the_list_it_starts_at_the_top_edge() {
    let flat = Area::new(0, 0, 1920, 400);
    let long = Sizes { list_height: 380.0, ..SIZES };
    let p = place(panel_at(100, 100, 1.0), long, flat, 1.0);
    assert!(p.layout.above);
    assert_eq!(p.card.top, 6);
}
