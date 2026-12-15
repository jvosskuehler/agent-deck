//! Der Ring in der Farbe des Zustands um die Vorschaubilder der Standby-Ablage (Ziehen,
//! Weglegen, Vorschau, Zurückholen). Die Pigmente stehen in `docs/DESIGN.md`.

use crate::view::Status;

/// Breite des Rings in Pixeln bei Skalierung `factor` (1.5 = 150 %): ein Pixel bei 100 %,
/// zwei bei 150 %, nie null.
pub fn ring_px(factor: f64) -> i64 {
    if factor.is_nan() { 1 } else { ((1.34 * factor).round() as i64).max(1) }
}

/// Farbe des Rings je Zustand (`0xRRGGBB`). Auch ein ruhender Agent bekommt eine: ein Bild
/// ganz ohne Rand sähe zwischen farbigen aus wie vergessen.
pub fn ring_rgb(status: Status, light: bool) -> u32 {
    match (status, light) {
        (Status::Waiting, true) => 0xE8813F,
        (Status::Thinking, true) => 0x4F86C6,
        (Status::Done, true) => 0x4FA36A,
        (Status::Lost, true) => 0xC4536F,
        (Status::Waiting, false) => 0xF5A27C,
        (Status::Thinking, false) => 0x8DB9EE,
        (Status::Done, false) => 0x86D2A3,
        (Status::Lost, false) => 0xF08A9E,
        (Status::Idle | Status::None, true) => 0x9893A5,
        (Status::Idle | Status::None, false) => 0x8E8A84,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ring_follows_the_scaling_and_never_vanishes() {
        assert_eq!(ring_px(1.0), 1);
        assert_eq!(ring_px(1.5), 2);
        assert_eq!(ring_px(2.0), 3);
        assert_eq!(ring_px(0.2), 1);
    }

    #[test]
    fn a_resting_agent_keeps_a_quiet_color() {
        assert_eq!(ring_rgb(Status::Idle, true), 0x9893A5);
        assert_eq!(ring_rgb(Status::None, false), 0x8E8A84);
    }
}
