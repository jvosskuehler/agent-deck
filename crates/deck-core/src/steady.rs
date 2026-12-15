//! Eine Uhr für Fristen, die Sprünge der Wanduhr nicht mitmacht.
//!
//! Kurz nach der Anmeldung stellt Windows die Uhr oft nach (Zeitserver), auch um Minuten.
//! Eine Frist auf der Wanduhr („60 s auf das Fenster warten“) gälte dann sofort als
//! abgelaufen, und dieselbe Session ginge ein zweites Mal auf. Die Warteschlangen des
//! Fortsetzens und Wiederherstellens rechnen darum auf dieser Uhr: Wanduhr beim ersten
//! Blick plus seitdem vergangene monotone Zeit. Sie steht auf derselben Skala wie die
//! Wanduhr, läuft aber nur vorwärts und ohne Sprünge.

#[derive(Debug, Clone, Default)]
pub struct Steady {
    base: Option<(f64, f64)>,
}

impl Steady {
    /// Die Zeit dieser Uhr. `mono`: eine monotone Uhr mit beliebigem Nullpunkt; `None` =
    /// keine (Tests mit vorgegebener Zeit), dann gilt die Wanduhr.
    pub fn at(&mut self, wall: f64, mono: Option<f64>) -> f64 {
        let Some(m) = mono else { return wall };
        let (w0, m0) = *self.base.get_or_insert((wall, m));
        w0 + (m - m0)
    }
}

#[cfg(test)]
mod tests {
    use super::Steady;

    #[test]
    fn a_jump_of_the_wall_clock_does_not_move_the_steady_time() {
        let mut s = Steady::default();
        assert_eq!(s.at(1_000.0, Some(5.0)), 1_000.0);
        assert_eq!(s.at(1_100.0, Some(15.0)), 1_010.0, "die Uhr sprang um 90 s vor, vergangen sind 10 s");
        assert_eq!(s.at(900.0, Some(16.0)), 1_011.0, "auch rückwärts kein Sprung");
    }

    #[test]
    fn without_a_monotonic_clock_the_wall_clock_counts() {
        let mut s = Steady::default();
        assert_eq!(s.at(1_000.0, None), 1_000.0);
        assert_eq!(s.at(1_600.0, None), 1_600.0);
    }
}
