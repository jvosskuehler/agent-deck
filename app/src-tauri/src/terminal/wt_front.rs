//! Agentenfenster nach vorn holen, maximieren, verstecken.

use super::*;

impl WtHost {
    /// Der Agent, dessen Fenster gerade vorne ist.
    pub fn slot_in_front(&self) -> Option<String> {
        let fg = self.fx.desktop.foreground();
        fg.filter(|w| w.class == wt::WINDOW_CLASS).and_then(|w| Self::slot_of_title(&self.hosts, &w.title))
    }

    /// Den Slot melden, dessen Fenster gerade vorne ist, einmal je Wechsel.
    pub fn drain_seen(&mut self) -> BTreeSet<String> {
        let slot = self.slot_in_front();
        if slot == self.last_fg {
            return BTreeSet::new();
        }
        self.last_fg = slot.clone();
        slot.into_iter().collect()
    }

    /// Das Fenster des Agenten nach vorn. `false` = der Slot lebt nicht.
    pub fn focus_pane(&mut self, slot: &str) -> bool {
        if !self.alive_slots().contains_key(slot) {
            return false;
        }
        let (d, slot) = (self.fx.desktop.clone(), slot.to_string());
        self.worker.run(move || {
            if let Some(h) = wt_tiles::hwnd_of(d.as_ref(), &slot) {
                let _ = d.focus(h);
            }
        });
        true
    }

    /// Vollbild-Taste ([`deck_win::arrange::toggle_maximize`]): das Fenster des Agenten
    /// maximieren und nach vorn holen; mit `may_restore` geht ein maximiertes zurück an
    /// seinen Platz. `false` = der Slot lebt nicht.
    pub fn toggle_maximize(&mut self, slot: &str, may_restore: bool) -> bool {
        if !self.alive_slots().contains_key(slot) {
            return false;
        }
        let (d, slot) = (self.fx.desktop.clone(), slot.to_string());
        self.worker.run(move || {
            let Some(h) = wt_tiles::hwnd_of(d.as_ref(), &slot) else { return };
            match d.toggle_maximize(h, may_restore) {
                Ok(true) => {
                    let _ = d.focus(h);
                }
                Ok(false) => {}
                Err(e) => note(format!("wt_host.maximize {slot}: {e}")),
            }
        });
        true
    }

    /// Klick auf den Repo-Namen: alle Fenster des Blocks nach vorn, das des ersten
    /// Agenten zuletzt und damit obenauf.
    pub fn raise_window(&mut self, win: &str) -> bool {
        let slots = self.terminals(win);
        if slots.is_empty() {
            return false;
        }
        let (d, hold) = (self.fx.desktop.clone(), self.frame_hold.clone());
        self.worker.run(move || {
            let _hold = Holding::start(&hold);
            let mut hwnds = Vec::new();
            for s in &slots {
                if let Some(h) = wt_tiles::hwnd_of(d.as_ref(), s)
                    && !hwnds.contains(&h)
                {
                    hwnds.push(h);
                }
            }
            for h in hwnds.into_iter().rev() {
                let _ = d.focus(h);
            }
        });
        true
    }

    /// Taste „alle nach vorn“ ([`wt_tiles::bring_front`]) für die lebenden unter `slots`.
    /// `false` = keiner lebt.
    pub fn front_all(&mut self, slots: &[String], cursor: Option<(i32, i32)>) -> bool {
        let alive = self.alive_slots();
        let slots: Vec<String> = slots.iter().filter(|s| alive.contains_key(*s)).cloned().collect();
        if slots.is_empty() {
            return false;
        }
        let (d, hold) = (self.fx.desktop.clone(), self.frame_hold.clone());
        self.worker.run(move || {
            let _hold = Holding::start(&hold);
            wt_tiles::bring_front(d.as_ref(), &slots, cursor, &|wait| crate::border_layers::catch_up(&hold, wait));
        });
        true
    }

    /// Liegen alle lebenden unter `slots` offen ([`wt_tiles::all_open`])?
    pub fn all_open(&mut self, slots: &[String]) -> bool {
        let alive = self.alive_slots();
        let slots: Vec<String> = slots.iter().filter(|s| alive.contains_key(*s)).cloned().collect();
        wt_tiles::all_open(self.fx.desktop.as_ref(), &slots)
    }

    /// Liegen die lebenden unter `slots` auf dem Monitor unter `cursor`
    /// ([`wt_tiles::on_cursor_monitor`])?
    pub fn on_cursor_monitor(&mut self, slots: &[String], cursor: Option<(i32, i32)>) -> bool {
        let alive = self.alive_slots();
        let slots: Vec<String> = slots.iter().filter(|s| alive.contains_key(*s)).cloned().collect();
        wt_tiles::on_cursor_monitor(self.fx.desktop.as_ref(), &slots, cursor)
    }

    /// Das fremde Fenster, das einen der lebenden unter `slots` verdeckt ([`wt_tiles::coverer`]).
    pub fn coverer(&mut self, slots: &[String]) -> Option<deck_win::Hwnd> {
        let alive = self.alive_slots();
        let slots: Vec<String> = slots.iter().filter(|s| alive.contains_key(*s)).cloned().collect();
        wt_tiles::coverer(self.fx.desktop.as_ref(), &slots)
    }

    /// Taste „alle nach vorn“, zweiter Druck ([`wt_tiles::hide`]): zurück nach `back`
    /// und die Agentenfenster minimieren.
    pub fn hide_all(&mut self, slots: &[String], back: Option<deck_win::Hwnd>) {
        let slots = slots.to_vec();
        let (d, hold) = (self.fx.desktop.clone(), self.frame_hold.clone());
        self.worker.run(move || {
            let _hold = Holding::start(&hold);
            wt_tiles::hide(d.as_ref(), &slots, back, &|wait| crate::border_layers::catch_up(&hold, wait));
        });
    }
}
