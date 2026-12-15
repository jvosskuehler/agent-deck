use serde_json::json;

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

#[test]
fn marks_are_ordered_by_number_not_by_the_time_of_parking() {
    let p = parked(&["A10", "A7", "B3"], &[]);
    assert_eq!(p.left, ["B3", "A7", "A10"]);
}

#[test]
fn a_slot_lies_on_one_side_only() {
    let mut p = parked(&["A7"], &[]);
    p.park("A7", Side::Right, 5.0);
    assert!(p.left.is_empty());
    assert_eq!(p.right, ["A7"]);
    // Umlegen ist kein neues Weglegen: die Liegezeit läuft weiter.
    assert_eq!(p.since["A7"], 0.0);
}

#[test]
fn an_unreadable_file_means_nothing_is_parked() {
    assert_eq!(Parked::load(None), Parked::default());
    assert_eq!(Parked::load(Some(json!([1, 2]))), Parked::default());
    let p = Parked::load(Some(json!({"left": ["A9", "A2"], "right": ["A2", "A4"]})));
    assert_eq!(p.left, ["A2", "A9"]);
    assert_eq!(p.right, ["A4"]);
}

#[test]
fn a_dead_agent_leaves_the_shelf() {
    let mut p = parked(&["A7", "A8"], &["A9"]);
    let alive = ["A8".to_string()].into_iter().collect();
    assert!(p.retain_alive(&alive));
    assert_eq!(p.left, ["A8"]);
    assert!(p.right.is_empty());
    assert!(!p.retain_alive(&alive));
}

#[test]
fn the_free_place_opens_where_the_number_belongs() {
    let p = parked(&["A7", "A8"], &[]);
    assert_eq!(p.index_with(Side::Left, "A3"), 0);
    assert_eq!(p.index_with(Side::Left, "A12"), 2);
    assert_eq!(p.index_with(Side::Right, "A3"), 0);
}

#[test]
fn the_column_is_centred_and_each_height_belongs_to_one_mark() {
    let (y0, total) = column(WORK, 2, 1.0);
    assert_eq!((y0, total), (473, 85));
    assert_eq!(mark_at(WORK, 2, 1.0, 480), Some(0));
    assert_eq!(mark_at(WORK, 2, 1.0, 530), Some(1));
    assert_eq!(mark_at(WORK, 2, 1.0, 300), None);
    assert_eq!(mark_at(WORK, 0, 1.0, 500), None);
}

#[test]
fn a_window_from_the_grid_parks_at_either_edge_or_stays() {
    assert_eq!(drop_target(Origin::Grid, (90, 500), WORK, 1.0, &[], None), Target::Park(Side::Left));
    assert_eq!(drop_target(Origin::Grid, (1850, 500), WORK, 1.0, &[], None), Target::Park(Side::Right));
    assert_eq!(drop_target(Origin::Grid, (900, 500), WORK, 1.0, &[], None), Target::Stay);
}

#[test]
fn a_mark_pulled_out_lands_in_the_nearest_cell() {
    let cells = [Area::new(0, 0, 960, 1032), Area::new(960, 0, 1920, 1032)];
    let from = Origin::Parked(Side::Left);
    assert_eq!(drop_target(from, (40, 500), WORK, 1.0, &cells, None), Target::Stay);
    assert_eq!(drop_target(from, (400, 500), WORK, 1.0, &cells, None), Target::Insert(0));
    assert_eq!(drop_target(from, (1400, 500), WORK, 1.0, &cells, None), Target::Insert(1));
    assert_eq!(drop_target(from, (1900, 500), WORK, 1.0, &cells, None), Target::Park(Side::Right));
}

#[test]
fn inserting_keeps_everyone_else_in_order() {
    let order = ["A1".to_string(), "A2".to_string(), "A3".to_string()];
    assert_eq!(insert_at(&order, "A7", 1), ["A1", "A7", "A2", "A3"]);
    assert_eq!(insert_at(&order, "A2", 9), ["A1", "A3", "A2"]);
}

#[test]
fn the_dragged_picture_hangs_at_the_pointer_and_docks_beside_the_free_place() {
    let t = thumb_rect((640, 516), (1000, 300), 1.0);
    assert_eq!((t.width(), t.height()), (320, 258));
    assert_eq!((t.left + t.right) / 2, 1000);
    let d = docked_rect((640, 516), WORK, Side::Right, 516, 1.0);
    assert_eq!(d.right, 1880);
    assert_eq!(d.width(), 192);
    let p = peek_rect((640, 516), WORK, Side::Left, 516, 1.0);
    assert_eq!((p.left, p.width(), p.height()), (389, 576, 464));
}

#[test]
fn the_preview_grows_with_the_screen_but_never_below_its_minimum() {
    let wide = Area::new(0, 0, 3440, 1392);
    assert_eq!(peek_rect((640, 516), wide, Side::Right, 696, 1.0).width(), 1032);
    let small = Area::new(0, 0, 1280, 680);
    assert_eq!(peek_rect((640, 516), small, Side::Right, 340, 1.0).width(), 480);
}

#[test]
fn a_tall_window_previews_narrower_so_it_stays_on_the_screen() {
    let p = peek_rect((500, 1000), WORK, Side::Left, 516, 1.0);
    assert_eq!((p.width(), p.height()), (361, 722));
}

#[test]
fn a_chat_brought_back_lands_behind_everyone_lying_in_their_screen_order() {
    let rows: Vec<String> = ["A3", "A1", "A4"].iter().map(|s| s.to_string()).collect();
    let others = lying_others(&rows, &BTreeSet::new(), "A2");
    assert_eq!(back_last(&others, "A2"), ["A3", "A1", "A4", "A2"]);
}

#[test]
fn parked_windows_shown_only_for_preview_or_drag_do_not_count_as_lying() {
    let rows: Vec<String> = ["A1", "A5", "A2", "A3"].iter().map(|s| s.to_string()).collect();
    let parked: BTreeSet<String> = ["A5".to_string(), "A2".to_string()].into_iter().collect();
    let others = lying_others(&rows, &parked, "A2");
    assert_eq!(others, ["A1", "A3"]);
    assert_eq!(back_last(&others, "A2"), ["A1", "A3", "A2"]);
}

#[test]
fn a_picture_glides_into_the_fully_extended_mark_at_its_own_edge() {
    let l = mark_area(WORK, Side::Left, 516, 1.0);
    assert_eq!((l.left, l.top, l.width(), l.height()), (0, 496, 22, 40));
    let r = mark_area(WORK, Side::Right, 516, 1.5);
    assert_eq!((r.right, r.width(), r.height()), (1920, 33, 60));
}

#[test]
fn the_seed_keeps_the_window_shape_and_sits_at_the_edge_beside_the_mark() {
    let work = Area::new(0, 0, 1920, 1040);
    let left = mark_seed((1600, 900), work, Side::Left, 500, 1.0);
    assert_eq!((left.left, left.height()), (0, 56));
    assert_eq!(left.width(), 56 * 1600 / 900);
    assert_eq!((left.top + left.bottom) / 2, 500);
    let right = mark_seed((1600, 900), work, Side::Right, 500, 1.5);
    assert_eq!((right.right, right.height()), (1920, 84));
}

#[test]
fn a_seed_never_gets_wider_than_a_quarter_of_the_screen_or_thinner_than_a_mark() {
    let work = Area::new(0, 0, 1920, 1040);
    assert_eq!(mark_seed((40000, 10), work, Side::Left, 500, 1.0).width(), 480);
    assert_eq!(mark_seed((1, 4000), work, Side::Left, 500, 1.0).width(), 22);
    assert_eq!(mark_seed((0, 0), work, Side::Left, 500, 1.0).width(), 56);
}
