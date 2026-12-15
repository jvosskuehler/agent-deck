use super::*;
use crate::standby::{Origin, Side, Target, drop_target, insert_at};

const WORK: Area = Area::new(0, 0, 1920, 1032);

fn v(s: &[&str]) -> Vec<String> {
    s.iter().map(|x| x.to_string()).collect()
}

/// 3 oben, 2 unten wie das Deck fünf Fenster auf 1920 Pixeln kachelt.
fn five() -> Vec<Area> {
    vec![
        Area::new(0, 0, 640, 516),
        Area::new(640, 0, 1280, 516),
        Area::new(1280, 0, 1920, 516),
        Area::new(0, 516, 640, 1032),
        Area::new(640, 516, 1280, 1032),
    ]
}

#[test]
fn the_pointer_means_the_nearest_cell_while_it_is_over_the_grid() {
    let cells = five();
    assert_eq!(cell_under(&cells, (300, 200)), Some(0));
    assert_eq!(cell_under(&cells, (900, 800)), Some(4));
    assert_eq!(cell_under(&cells, (650, 500)), Some(1), "nahe der Fuge zählt die nächste Kachel");
}

#[test]
fn beside_the_grid_the_pointer_means_no_cell() {
    assert_eq!(cell_under(&five(), (2500, 300)), None, "anderer Monitor");
    assert_eq!(cell_under(&five(), (300, 1100)), None, "unter dem Raster");
    assert_eq!(cell_under(&[], (300, 200)), None);
}

#[test]
fn a_window_belongs_to_the_cell_its_centre_lies_in() {
    assert_eq!(cell_of(&five(), Area::new(1281, 1, 1919, 515)), Some(2));
    assert_eq!(cell_of(&five(), Area::new(2000, 0, 2640, 516)), None, "außerhalb des Rasters");
}

#[test]
fn a_window_from_the_grid_is_inserted_where_it_is_dropped() {
    let cells = five();
    let from = Origin::Grid;
    assert_eq!(drop_target(from, (500, 200), WORK, 1.0, &cells, Some(2)), Target::Insert(0));
    assert_eq!(drop_target(from, (900, 800), WORK, 1.0, &cells, Some(2)), Target::Insert(4));
}

#[test]
fn dropping_a_window_on_its_own_cell_or_beside_the_grid_changes_nothing() {
    let cells = five();
    let from = Origin::Grid;
    assert_eq!(drop_target(from, (1600, 200), WORK, 1.0, &cells, Some(2)), Target::Stay);
    assert_eq!(drop_target(from, (900, 1100), WORK, 1.0, &cells, Some(2)), Target::Stay);
    assert_eq!(drop_target(from, (500, 200), WORK, 1.0, &cells, None), Target::Stay, "Fenster lag nicht im Raster");
}

#[test]
fn the_edge_still_parks_a_window_from_the_grid() {
    let cells = five();
    assert_eq!(drop_target(Origin::Grid, (60, 200), WORK, 1.0, &cells, Some(2)), Target::Park(Side::Left));
    assert_eq!(drop_target(Origin::Grid, (1880, 200), WORK, 1.0, &cells, Some(0)), Target::Park(Side::Right));
}

#[test]
fn the_moved_chat_takes_its_place_and_everyone_between_moves_on_by_one() {
    // A B [D] / C E, D nach oben links: D A B / C E.
    let lying = v(&["A1", "A2", "A3", "A5"]);
    assert_eq!(insert_at(&lying, "A4", 0), v(&["A4", "A1", "A2", "A3", "A5"]));
    assert_eq!(insert_at(&lying, "A4", 4), v(&["A1", "A2", "A3", "A5", "A4"]), "ganz nach hinten");
}

#[test]
fn the_new_order_is_reported_in_the_rows_of_the_grid() {
    let order = v(&["A4", "A1", "A2", "A3", "A5"]);
    assert_eq!(rows_in(&five(), &order), [v(&["A4", "A1", "A2"]), v(&["A3", "A5"])]);
}

#[test]
fn cards_follow_the_grid_and_parked_ones_keep_their_place_behind() {
    let saved = v(&["A1", "A7", "A2", "A3"]);
    let live = v(&["A1", "A2", "A3", "A7", "A9"]);
    let cards = cards_after_move(&v(&["A3", "A1", "A2"]), &saved, &live);
    assert_eq!(cards, v(&["A3", "A1", "A2", "A7", "A9"]));
}
