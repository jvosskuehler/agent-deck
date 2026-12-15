//! Reihenfolge beim Nachkacheln (`arrange::keep_order`).
use deck_core::arrange::{keep_order, order_now, rows_like, tile_set};

fn v(s: &[&str]) -> Vec<String> {
    s.iter().map(|x| x.to_string()).collect()
}

#[test]
fn closing_one_leaves_each_remaining_window_exactly_once_in_its_place() {
    let lying = v(&["A1", "A2", "A3"]);
    let live = v(&["A1", "A2", "A3"]);
    assert_eq!(keep_order(&lying, &live, Some("A2")), v(&["A1", "A3"]));
}

#[test]
fn windows_keep_the_order_they_lie_in_and_new_ones_come_last() {
    let lying = v(&["A3", "A1"]);
    let live = v(&["A1", "A2", "A3"]);
    assert_eq!(keep_order(&lying, &live, None), v(&["A3", "A1", "A2"]));
}

#[test]
fn a_window_that_lies_there_but_no_longer_lives_is_left_out() {
    let lying = v(&["A1", "A9", "A2"]);
    let live = v(&["A2", "A1"]);
    assert_eq!(keep_order(&lying, &live, None), v(&["A1", "A2"]));
}

use deck_core::arrange::order_in_restart;

#[test]
fn a_window_away_for_its_restart_keeps_its_place_when_a_neighbour_restarts_too() {
    let before = v(&["A1", "A2", "A3", "A4", "A5"]);
    // A2 ist gerade weg (sein Neustart läuft), jetzt beginnt der von A3.
    let lying = v(&["A1", "A3", "A4", "A5"]);
    let live = v(&["A1", "A3", "A4", "A5"]);
    assert_eq!(order_in_restart(&before, &lying, &live, &v(&["A2"])), before);
}

#[test]
fn the_first_restart_of_a_block_takes_the_order_the_windows_lie_in() {
    let lying = v(&["A3", "A1", "A2"]);
    let live = v(&["A1", "A2", "A3"]);
    assert_eq!(order_in_restart(&[], &lying, &live, &[]), lying);
}

#[test]
fn an_agent_closed_during_a_restart_drops_out_and_a_new_one_comes_last() {
    let before = v(&["A1", "A2", "A3"]);
    let live = v(&["A1", "A4"]);
    assert_eq!(order_in_restart(&before, &v(&["A1", "A4"]), &live, &v(&["A2"])), v(&["A1", "A2", "A4"]));
}

use deck_core::arrange::{Screen, resized_in_place};

fn screen(name: &str, w: i64, h: i64, scale: f64) -> Screen {
    (name.to_string(), (0, 0, w, h), scale)
}

#[test]
fn a_new_resolution_on_the_same_monitor_retiles() {
    let before = vec![screen("D1", 1920, 1040, 1.0)];
    assert!(resized_in_place(&before, &[screen("D1", 2560, 1400, 1.0)]));
    assert!(resized_in_place(&before, &[screen("D1", 1920, 1040, 1.5)]), "andere Skalierung");
    assert!(!resized_in_place(&before, &before.clone()), "nichts geändert");
}

#[test]
fn a_monitor_coming_or_going_leaves_the_windows_to_the_user() {
    let one = vec![screen("D1", 1920, 1040, 1.0)];
    let two = vec![screen("D1", 1920, 1040, 1.0), screen("D2", 2560, 1400, 1.25)];
    assert!(!resized_in_place(&two, &one), "Monitor weg (KVM)");
    assert!(!resized_in_place(&one, &two), "Monitor dazu");
    assert!(!resized_in_place(&[], &one), "erster Blick");
}

#[test]
fn a_window_that_opened_after_the_job_was_queued_is_tiled_with_its_block() {
    let known = v(&["A1", "A2"]);
    let on_screen = v(&["A2", "A1", "A3"]);
    assert_eq!(tile_set(&known, &on_screen, &[]), v(&["A1", "A2", "A3"]));
}

#[test]
fn newcomers_follow_the_known_order_by_slot_number_not_by_name() {
    let known = v(&["A3", "A1"]);
    let on_screen = v(&["A10", "A9", "A1", "A3"]);
    assert_eq!(tile_set(&known, &on_screen, &[]), v(&["A3", "A1", "A9", "A10"]));
}

#[test]
fn a_parked_window_is_not_tiled_even_while_it_is_shown() {
    let known = v(&["A1", "A2"]);
    let on_screen = v(&["A1", "A2", "A3"]);
    assert_eq!(tile_set(&known, &on_screen, &v(&["A2"])), v(&["A1", "A3"]));
}

#[test]
fn a_known_window_that_is_briefly_gone_keeps_its_place() {
    // Ein Agent im Neustart (Kontowechsel) hat kurz kein Fenster.
    assert_eq!(tile_set(&v(&["A1", "A2", "A3"]), &v(&["A1", "A3"]), &[]), v(&["A1", "A2", "A3"]));
}

#[test]
fn a_fresh_window_still_lying_where_it_opened_comes_last_not_where_it_lies() {
    // A5 ging unten in der Mitte auf, zwischen A3 und A4.
    let lying = v(&["A1", "A2", "A3", "A5", "A4"]);
    let before = v(&["A1", "A2", "A3", "A4"]);
    let set = v(&["A1", "A2", "A3", "A4", "A5"]);
    assert_eq!(order_now(None, &lying, &before, &set), v(&["A1", "A2", "A3", "A4", "A5"]));
}

#[test]
fn an_order_sorted_by_hand_survives_a_new_agent() {
    let lying = v(&["A3", "A1", "A2", "A4"]);
    let before = v(&["A1", "A2", "A3"]);
    let set = v(&["A1", "A2", "A3", "A4"]);
    assert_eq!(order_now(None, &lying, &before, &set), v(&["A3", "A1", "A2", "A4"]));
}

#[test]
fn a_landing_place_from_the_shelf_wins_over_the_screen() {
    let explicit = v(&["A2", "A1", "A3"]);
    let set = v(&["A1", "A2", "A3"]);
    assert_eq!(order_now(Some(&explicit), &v(&["A1", "A2", "A3"]), &set, &set), v(&["A2", "A1", "A3"]));
}

#[test]
fn after_a_restart_of_the_deck_the_windows_keep_the_order_they_lie_in() {
    let lying = v(&["A2", "A1", "A3"]);
    let set = v(&["A1", "A2", "A3"]);
    assert_eq!(order_now(None, &lying, &[], &set), v(&["A2", "A1", "A3"]));
}

#[test]
fn reordering_keeps_the_row_lengths_until_the_windows_are_measured_again() {
    let rows = vec![v(&["A1", "A2"]), v(&["A3"])];
    assert_eq!(rows_like(&rows, &v(&["A1", "A3", "A2"])), Some(vec![v(&["A1", "A3"]), v(&["A2"])]));
}

#[test]
fn rows_are_not_guessed_when_the_number_of_windows_changed() {
    let rows = vec![v(&["A1", "A2"]), v(&["A3"])];
    assert_eq!(rows_like(&rows, &v(&["A1", "A2"])), None);
    assert_eq!(rows_like(&[], &[]), None);
}
