//! Die Sprechtaste (Vorgabe Strg rechts): einmal tippen startet die Aufnahme, nochmal tippen beendet
//! sie, Esc verwirft sie. Eine andere Taste, solange sie unten ist, heißt Tastenkürzel
//! (Strg+C). Umschalt beim Start oder beim Stopp lässt den Text danach glätten.

use super::talk_key::{VK_LCONTROL, VK_RMENU, modifier};

pub const VK_SHIFT: u32 = 0x10;
pub const VK_ESCAPE: u32 = 0x1B;
pub const VK_LSHIFT: u32 = 0xA0;
pub const VK_RSHIFT: u32 = 0xA1;
pub const VK_RCONTROL: u32 = 0xA3;

/// Kürzer war ein Doppeltippen, kein Diktat.
pub const MIN_MS: u64 = 300;

/// Danach endet eine vergessene Aufnahme von selbst.
pub const MAX_MS: u64 = 5 * 60_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Schon beim Drücken, damit kein Wortanfang fehlt.
    Start { polish: bool },
    /// Losgelassen ohne andere Taste: es war kein Tastenkürzel, die Aufnahme läuft weiter.
    Confirm,
    /// Umschalt kam beim Start noch dazu.
    Polish,
    Finish { polish: bool },
    Cancel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Idle,
    /// Die Taste ist zum Start unten.
    Starting { since: u64, polish: bool },
    Recording { since: u64, polish: bool },
    /// Die Taste ist zum Stopp unten.
    Stopping { since: u64, polish: bool },
    /// Tastenkürzel während der Aufnahme: sie läuft weiter.
    Shortcut { since: u64, polish: bool },
    /// Abgebrochen oder nicht für uns: bis zum Loslassen nichts tun.
    Ignored,
}

#[derive(Debug)]
pub struct Trigger {
    state: State,
    shift: bool,
    key: u32,
    mods: u32,
}

impl Default for Trigger {
    fn default() -> Self {
        Trigger { state: State::Idle, shift: false, key: VK_RCONTROL, mods: 0 }
    }
}

impl Trigger {
    /// Eine laufende Aufnahme bleibt und endet mit der neuen Taste.
    pub fn set_key(&mut self, vk: u32, mods: u32) {
        self.key = vk;
        self.mods = mods;
    }

    /// Mit C als Sprechtaste bleibt Strg+C, was es ist. Eine Wiederholung zählt weiter, auch
    /// wenn die Zusatztaste schon losgelassen ist.
    fn is_tap(&self, vk: u32, mods: u32) -> bool {
        let under_way = !matches!(self.state, State::Idle | State::Recording { .. });
        vk == self.key && (under_way || modifier(vk).is_some() || mods == self.mods)
    }

    /// Eine Taste ging runter oder hoch, `mods` sind die Zusatztasten dabei. `agent_in_front` wird nur beim Start und bei Esc
    /// gefragt; stoppen geht aus jedem Fenster.
    pub fn key(&mut self, vk: u32, down: bool, mods: u32, now: u64, agent_in_front: impl FnOnce() -> bool) -> Option<Action> {
        match vk {
            _ if down && self.is_tap(vk, mods) => self.press(now, agent_in_front),
            _ if !down && vk == self.key => self.release(now),
            // Gehört zu AltGr, kein Tastenkürzel.
            VK_LCONTROL if self.key == VK_RMENU => None,
            VK_SHIFT | VK_LSHIFT | VK_RSHIFT => {
                self.shift = down;
                match &mut self.state {
                    State::Starting { polish, .. } if down && !*polish => {
                        *polish = true;
                        Some(Action::Polish)
                    }
                    State::Stopping { polish, .. } if down => {
                        *polish = true;
                        None
                    }
                    _ => None,
                }
            }
            VK_ESCAPE if down && matches!(self.state, State::Recording { .. }) => {
                if !agent_in_front() {
                    return None;
                }
                self.state = State::Idle;
                Some(Action::Cancel)
            }
            _ if down => match self.state {
                State::Starting { .. } => {
                    self.state = State::Ignored;
                    Some(Action::Cancel)
                }
                State::Stopping { since, polish } => {
                    self.state = State::Shortcut { since, polish };
                    None
                }
                _ => None,
            },
            _ => None,
        }
    }

    /// Regelmäßig rufen: fängt ein verlorenes Loslassen auf (Sperrbildschirm, UAC) und
    /// beendet eine vergessene Aufnahme.
    pub fn tick(&mut self, now: u64, physically_down: bool) -> Option<Action> {
        match self.state {
            State::Recording { since, polish } if now.saturating_sub(since) >= MAX_MS => {
                self.state = State::Idle;
                Some(Action::Finish { polish })
            }
            State::Idle | State::Recording { .. } => None,
            _ if physically_down => None,
            _ => self.release(now),
        }
    }

    /// Es läuft keine Aufnahme (mehr): nicht verbunden, kein Mikrofon, kein Agent.
    pub fn reset(&mut self) {
        self.state = match self.state {
            State::Idle | State::Recording { .. } => State::Idle,
            _ => State::Ignored,
        };
    }

    fn press(&mut self, now: u64, agent_in_front: impl FnOnce() -> bool) -> Option<Action> {
        match self.state {
            State::Idle if agent_in_front() => {
                self.state = State::Starting { since: now, polish: self.shift };
                Some(Action::Start { polish: self.shift })
            }
            State::Idle => {
                self.state = State::Ignored;
                None
            }
            State::Recording { since, polish } => {
                self.state = State::Stopping { since, polish: polish || self.shift };
                None
            }
            // Tastenwiederholung.
            _ => None,
        }
    }

    fn release(&mut self, now: u64) -> Option<Action> {
        let (next, action) = match self.state {
            State::Starting { since, polish } => (State::Recording { since, polish }, Some(Action::Confirm)),
            State::Stopping { since, .. } if now.saturating_sub(since) < MIN_MS => (State::Idle, Some(Action::Cancel)),
            State::Stopping { polish, .. } => (State::Idle, Some(Action::Finish { polish })),
            State::Shortcut { since, polish } => (State::Recording { since, polish }, None),
            State::Ignored => (State::Idle, None),
            same @ (State::Idle | State::Recording { .. }) => (same, None),
        };
        self.state = next;
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dictation::talk_key::MOD_CTRL;

    const C: u32 = 0x43;

    fn press(t: &mut Trigger, vk: u32, now: u64) -> Option<Action> {
        t.key(vk, true, 0, now, || true)
    }

    fn release(t: &mut Trigger, vk: u32, now: u64) -> Option<Action> {
        t.key(vk, false, 0, now, || true)
    }

    fn tap(t: &mut Trigger, now: u64) -> [Option<Action>; 2] {
        [press(t, VK_RCONTROL, now), release(t, VK_RCONTROL, now + 80)]
    }

    const STARTED: [Option<Action>; 2] = [Some(Action::Start { polish: false }), Some(Action::Confirm)];
    const STOPPED: [Option<Action>; 2] = [None, Some(Action::Finish { polish: false })];

    #[test]
    fn one_tap_starts_and_the_next_one_stops() {
        let mut t = Trigger::default();
        assert_eq!(tap(&mut t, 0), STARTED);
        assert_eq!(t.tick(60_000, false), None);
        assert_eq!(tap(&mut t, 61_000), STOPPED);
        assert_eq!(tap(&mut t, 62_000), STARTED);
    }

    #[test]
    fn holding_the_key_counts_as_one_tap() {
        let mut t = Trigger::default();
        press(&mut t, VK_RCONTROL, 0);
        assert_eq!(press(&mut t, VK_RCONTROL, 500), None, "Tastenwiederholung");
        assert_eq!(release(&mut t, VK_RCONTROL, 2000), Some(Action::Confirm));
        assert_eq!(tap(&mut t, 3000), STOPPED);
    }

    #[test]
    fn a_shortcut_with_right_ctrl_never_starts_a_recording() {
        let mut t = Trigger::default();
        press(&mut t, VK_RCONTROL, 0);
        assert_eq!(press(&mut t, C, 100), Some(Action::Cancel));
        assert_eq!(press(&mut t, VK_RCONTROL, 130), None, "Tastenwiederholung");
        assert_eq!(release(&mut t, VK_RCONTROL, 900), None);
        assert_eq!(tap(&mut t, 1000), STARTED);
    }

    #[test]
    fn typing_and_shortcuts_leave_a_running_recording_alone() {
        let mut t = Trigger::default();
        tap(&mut t, 0);
        assert_eq!(press(&mut t, VK_LSHIFT, 500), None);
        assert_eq!(press(&mut t, C, 510), None);
        release(&mut t, VK_LSHIFT, 520);
        assert_eq!(press(&mut t, VK_RCONTROL, 1000), None);
        assert_eq!(press(&mut t, C, 1050), None);
        assert_eq!(release(&mut t, VK_RCONTROL, 1100), None);
        assert_eq!(tap(&mut t, 2000), STOPPED, "Großbuchstaben heißen nicht glätten");
    }

    #[test]
    fn escape_discards_only_in_front_of_an_agent() {
        let mut t = Trigger::default();
        assert_eq!(press(&mut t, VK_ESCAPE, 0), None);
        tap(&mut t, 100);
        assert_eq!(t.key(VK_ESCAPE, true, 0, 900, || false), None);
        assert_eq!(press(&mut t, VK_ESCAPE, 1000), Some(Action::Cancel));
        assert_eq!(tap(&mut t, 2000), STARTED);
    }

    #[test]
    fn a_double_tap_records_nothing() {
        let mut t = Trigger::default();
        tap(&mut t, 0);
        assert_eq!(tap(&mut t, 150), [None, Some(Action::Cancel)]);
    }

    #[test]
    fn shift_at_the_start_or_at_the_stop_asks_for_polishing() {
        let polished = Some(Action::Finish { polish: true });
        let mut t = Trigger::default();
        press(&mut t, VK_LSHIFT, 0);
        assert_eq!(press(&mut t, VK_RCONTROL, 10), Some(Action::Start { polish: true }));
        release(&mut t, VK_RCONTROL, 90);
        release(&mut t, VK_LSHIFT, 100);
        assert_eq!(tap(&mut t, 2000), [None, polished]);

        press(&mut t, VK_RCONTROL, 3000);
        assert_eq!(press(&mut t, VK_RSHIFT, 3050), Some(Action::Polish));
        release(&mut t, VK_RCONTROL, 3100);
        release(&mut t, VK_RSHIFT, 3110);
        assert_eq!(tap(&mut t, 5000), [None, polished]);

        tap(&mut t, 6000);
        press(&mut t, VK_LSHIFT, 7000);
        assert_eq!(tap(&mut t, 7010), [None, polished]);
    }

    #[test]
    fn without_an_agent_in_front_it_never_starts_but_still_stops() {
        let mut t = Trigger::default();
        assert_eq!(t.key(VK_RCONTROL, true, 0, 0, || false), None);
        assert_eq!(press(&mut t, VK_RCONTROL, 60), None, "Wiederholung nach Fensterwechsel startet nicht");
        assert_eq!(release(&mut t, VK_RCONTROL, 900), None);
        tap(&mut t, 1000);
        t.key(VK_RCONTROL, true, 0, 3000, || false);
        assert_eq!(release(&mut t, VK_RCONTROL, 3080), Some(Action::Finish { polish: false }));
    }

    #[test]
    fn a_lost_release_and_a_forgotten_recording_are_caught() {
        let mut t = Trigger::default();
        press(&mut t, VK_RCONTROL, 0);
        assert_eq!(t.tick(1000, true), None);
        assert_eq!(t.tick(1100, false), Some(Action::Confirm));
        assert_eq!(t.tick(MAX_MS, false), Some(Action::Finish { polish: false }));
        tap(&mut t, MAX_MS + 1000);
        press(&mut t, VK_RCONTROL, MAX_MS + 5000);
        assert_eq!(t.tick(MAX_MS + 5100, false), Some(Action::Finish { polish: false }));
    }

    #[test]
    fn after_a_reset_the_next_tap_starts_again() {
        let mut t = Trigger::default();
        tap(&mut t, 0);
        t.reset();
        assert_eq!(tap(&mut t, 1000), STARTED);
        press(&mut t, VK_RCONTROL, 2000);
        t.reset();
        assert_eq!(release(&mut t, VK_RCONTROL, 2080), None);
        assert_eq!(tap(&mut t, 3000), STARTED);
    }

    #[test]
    fn another_key_takes_over_and_right_ctrl_is_free_again() {
        const F9: u32 = 0x78;
        let mut t = Trigger::default();
        t.set_key(F9, 0);
        assert_eq!(tap(&mut t, 0), [None, None]);
        assert_eq!([press(&mut t, F9, 1000), release(&mut t, F9, 1080)], STARTED);
        t.set_key(VK_RCONTROL, 0);
        assert_eq!(tap(&mut t, 5000), STOPPED, "umgestellt während der Aufnahme");
    }

    #[test]
    fn alt_gr_is_not_mistaken_for_a_shortcut_with_ctrl() {
        let mut t = Trigger::default();
        t.set_key(VK_RMENU, 0);
        press(&mut t, VK_LCONTROL, 0);
        assert_eq!(press(&mut t, VK_RMENU, 1), STARTED[0]);
        assert_eq!(press(&mut t, VK_LCONTROL, 500), None, "Tastenwiederholung");
        release(&mut t, VK_LCONTROL, 600);
        assert_eq!(release(&mut t, VK_RMENU, 601), STARTED[1]);
    }

    #[test]
    fn a_letter_as_the_key_leaves_shortcuts_with_it_alone() {
        let mut t = Trigger::default();
        t.set_key(C, 0);
        assert_eq!(t.key(C, true, MOD_CTRL, 0, || true), None);
        assert_eq!(release(&mut t, C, 50), None);
        assert_eq!([press(&mut t, C, 1000), release(&mut t, C, 1080)], STARTED);
        assert_eq!(t.key(C, true, MOD_CTRL, 2000, || true), None);
        assert_eq!(release(&mut t, C, 2050), None, "Strg+C beendet die Aufnahme nicht");
        assert_eq!([press(&mut t, C, 3000), release(&mut t, C, 3080)], STOPPED);
    }

    #[test]
    fn a_combination_counts_only_whole_and_in_any_order_of_release() {
        let mut t = Trigger::default();
        t.set_key(C, MOD_CTRL);
        assert_eq!([press(&mut t, C, 0), release(&mut t, C, 80)], [None, None]);
        press(&mut t, VK_LCONTROL, 990);
        assert_eq!(t.key(C, true, MOD_CTRL, 1000, || true), STARTED[0]);
        release(&mut t, VK_LCONTROL, 1040);
        assert_eq!(press(&mut t, C, 1060), None, "Tastenwiederholung ohne Strg");
        assert_eq!(release(&mut t, C, 1080), STARTED[1]);
        assert_eq!(t.key(C, true, MOD_CTRL, 2000, || true), None);
        assert_eq!(release(&mut t, C, 2080), STOPPED[1]);
    }
}
