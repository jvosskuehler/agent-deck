//! Ein Chat wird im Raster an einen anderen Platz gezogen: welche Kachel der Zeiger meint,
//! aus welcher das Fenster kam, und wie Raster und Karten danach liegen.
//!
//! Eingefügt wird, nicht getauscht: der Chat kommt an den Zielplatz, alle dazwischen rücken
//! um eins weiter (`standby::insert_at`). Fenster und Takt stehen in
//! `app/src-tauri/src/standby/standby_drag.rs` und `standby_reorder.rs`.

use crate::arrange::keep_order;
use crate::dock::Area;

fn center(a: Area) -> (i32, i32) {
    ((a.left + a.right) / 2, (a.top + a.bottom) / 2)
}

fn dist_sq(a: Area, (x, y): (i32, i32)) -> i64 {
    let (cx, cy) = center(a);
    let (dx, dy) = (i64::from(cx - x), i64::from(cy - y));
    dx * dx + dy * dy
}

/// Die Kachel, die der Zeiger meint: die nächste, solange er über dem Raster steht (die
/// Fugen zwischen den Kacheln zählen dazu). Neben dem Raster, etwa auf einem anderen
/// Monitor, meint er keine.
pub fn cell_under(cells: &[Area], pointer: (i32, i32)) -> Option<usize> {
    let left = cells.iter().map(|c| c.left).min()?;
    let top = cells.iter().map(|c| c.top).min()?;
    let right = cells.iter().map(|c| c.right).max()?;
    let bottom = cells.iter().map(|c| c.bottom).max()?;
    if !Area::new(left, top, right, bottom).contains(pointer.0, pointer.1, 0) {
        return None;
    }
    cells.iter().enumerate().min_by_key(|(_, c)| dist_sq(**c, pointer)).map(|(i, _)| i)
}

/// Die Kachel, in der ein Fenster liegt (sein Mittelpunkt). Keine, wenn es nicht im Raster
/// liegt: dann gibt es auch keinen Platz, an den es umziehen könnte.
pub fn cell_of(cells: &[Area], window: Area) -> Option<usize> {
    let (x, y) = center(window);
    cells.iter().position(|c| c.contains(x, y, 0))
}

/// `order` in den Reihen der Kacheln (gleiche Oberkante = eine Reihe). So meldet der Host
/// die neue Lage, bevor die Fenster dort angekommen sind.
pub fn rows_in(cells: &[Area], order: &[String]) -> Vec<Vec<String>> {
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut last_top = None;
    for (slot, cell) in order.iter().zip(cells) {
        match rows.last_mut() {
            Some(row) if last_top == Some(cell.top) => row.push(slot.clone()),
            _ => rows.push(vec![slot.clone()]),
        }
        last_top = Some(cell.top);
    }
    rows
}

/// Kartenreihenfolge eines Blocks nach dem Umsortieren im Raster: die liegenden Chats wie im
/// Raster, dahinter die übrigen (weggelegt, minimiert) in ihrer bisherigen Reihenfolge.
pub fn cards_after_move(lying: &[String], saved: &[String], live: &[String]) -> Vec<String> {
    keep_order(&[lying, saved].concat(), live, None)
}

#[cfg(test)]
#[path = "grid_move_tests.rs"]
mod tests;
