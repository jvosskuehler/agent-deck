//! Wer lebt: `.wtpid`-Dateien mit lebender Shell, was seit dem letzten Blick starb und
//! welche Namen gerade vergeben sind.

use super::*;

/// So lange gilt ein angeforderter Slot-Name als vergeben (s).
pub(super) const PENDING_TTL_S: f64 = 30.0;

/// `terminals()` wird je Takt dutzendfach gefragt (s).
pub(super) const ALIVE_CACHE_S: f64 = 0.3;

impl WtHost {
    /// Lebt sicher kein Agent mehr (und nicht nur der Zustandsordner gerade unlesbar)?
    pub fn nobody_alive(&mut self) -> bool {
        self.alive_slots().is_empty() && !self.unreadable
    }

    /// `{slot: pid}` jedes Panes, dessen Shell noch läuft. Tote PID-Dateien fliegen
    /// raus: eine liegengebliebene soll nicht Jahre später auf eine fremde PID zeigen.
    pub fn alive_slots(&mut self) -> BTreeMap<String, u32> {
        let now = (self.clock)();
        if (0.0..ALIVE_CACHE_S).contains(&(now - self.alive_ts)) {
            return self.alive.clone();
        }
        for slot in self.fx.desktop.keep_names(wt::PROFILE, wt::is_slot) {
            crate::applog::note(format!("Fenster {slot}: Windows Terminal hatte es umbenannt, Name zurückgesetzt"));
        }
        let mut out = BTreeMap::new();
        let mut started = BTreeMap::new();
        let mut shells = BTreeMap::new();
        let listing = fs::read_dir(&self.setup.state_dir);
        self.unreadable = listing.is_err();
        let names = listing
            .map(|rd| rd.flatten().filter_map(|e| e.file_name().into_string().ok()).collect::<Vec<_>>())
            .unwrap_or_default();
        for name in names {
            let Some(slot) = name.strip_suffix(wt::PID_SUFFIX) else { continue };
            let path = self.setup.state_dir.join(&name);
            let Some((pid, created)) = load_json(&path).as_ref().and_then(wt::parse_pidfile) else { continue };
            match self.fx.procs.process_start(pid) {
                Some(start) if wt::same_start(start as i64, created) => {
                    out.insert(slot.to_string(), pid);
                    started.insert(slot.to_string(), wt::filetime_unix(created));
                    shells.insert(slot.to_string(), (pid, created));
                }
                _ => {
                    let _ = fs::remove_file(&path);
                    let _ = fs::remove_file(deck_core::claude::exit_reason::exit_path(&self.setup.state_dir, slot));
                    // Auch ein Neustart durch das Deck (Kontowechsel) ist kein Absturz.
                    let by_deck = self.closing.remove(slot) | self.restarts.contains_key(slot);
                    // Die Reserve war nie ein Agent: ihr Tod ist kein Absturz.
                    if !self.reserve.is(slot) {
                        self.ended.push(Ended { slot: slot.to_string(), by_deck, at_start: !self.scanned, restart_cut: None });
                    }
                }
            }
        }
        if !self.scanned {
            self.find_cut_restarts(&out);
        }
        self.reap_doomed(&mut out, &mut started, now);
        self.reap_dropped_restarts(&mut out, &mut started, now);
        // Die versteckte Reserve lebt, ist aber (noch) kein Agent: raus aus der Liste.
        self.reserve.pid = self.reserve.slot().and_then(|r| out.remove(r));
        if let Some(r) = self.reserve.slot() {
            started.remove(r);
        }
        self.learn_envs(&out);
        self.note_new_agents(&out, now);
        self.scanned = true;
        self.alive = out.clone();
        self.started = started;
        shells.retain(|s, _| out.contains_key(s));
        self.shells = shells;
        self.alive_ts = now;
        self.pending.retain(|n, t| !out.contains_key(n) && now - *t <= PENDING_TTL_S);
        self.measure_cell(&out);
        // Neu kacheln, sobald ein Agent dazukommt oder geht. Die PID-Datei schreibt die
        // Shell IM Fenster: es steht also schon, wenn der Slot hier auftaucht. Gehen zählt
        // schon, wenn das Fenster weg ist: die Shell stirbt erst eine gute Sekunde später
        // (Claude räumt auf), so lange stünde sonst ein Loch im Raster.
        let windows: BTreeSet<String> = self
            .fx
            .desktop
            .class_windows(wt::WINDOW_CLASS)
            .into_iter()
            .filter_map(|w| wt::slot_from_title(Some(&w.title)))
            .collect();
        let names: Vec<String> = out.keys().filter(|s| windows.contains(*s) && !self.parked.contains(*s)).cloned().collect();
        // Ein Agent im Neustart (`wt_restart.rs`) zählt weiter mit: sein Fenster ist nur
        // kurz weg und kommt an derselben Stelle wieder.
        let mut steady: BTreeSet<String> = names.iter().cloned().collect();
        steady.extend(self.restarting(now));
        let steady: Vec<String> = steady.into_iter().collect();
        for win in self.hosts().into_keys() {
            let slots = wt::slots_of(&win, &steady);
            let before = self.tiler.seen(&win);
            if self.tiler.changed(&win, &slots) {
                // Wer schon liegt, behält seinen Platz in der Reihenfolge, Neue kommen
                // hinten dazu (`arrange::order_now`). Lage und Menge zählen erst, wenn der
                // Auftrag läuft: vorher steht womöglich noch ein Öffnen in der Schlange.
                self.screen.remove(&win);
                let explicit = self.next_order.remove(&win);
                let (d, hold, parked) = (self.fx.desktop.clone(), self.frame_hold.clone(), self.parked_now.clone());
                let block = win.clone();
                self.worker.run(move || {
                    let d = d.as_ref();
                    let set = open::tile_now(d, &block, &slots, &parked);
                    let lying = wt_tiles::screen_rows(d, &set).concat();
                    let order = deck_core::arrange::order_now(explicit.as_deref(), &lying, &before, &set);
                    retile_veiled(d, &order, &hold);
                });
                self.settle.retain(|(w, _)| *w != win);
                self.settle.extend(SETTLE_AFTER_S.iter().map(|dt| (win.clone(), now + dt)));
            }
        }
        self.watch_screens(now);
        self.settle_due(now, &names);
        out
    }

    /// Neue Agenten ins Protokoll (Slot und PID, nichts vom Inhalt); beim ersten Blick
    /// die schon laufenden in einer Zeile.
    pub(super) fn note_new_agents(&self, out: &BTreeMap<String, u32>, now: f64) {
        if !self.scanned {
            if !out.is_empty() {
                note(format!("Agenten beim Start: {}", out.keys().cloned().collect::<Vec<_>>().join(", ")));
            }
            return;
        }
        // Eine eben beendete Reserve steht noch kurz in der Liste, bis ihre Shell weg ist.
        for (slot, pid) in out.iter().filter(|(s, _)| !self.alive.contains_key(*s) && !self.closing.contains(*s)) {
            match self.pending.get(slot) {
                Some(t) => note(format!("Agent {slot} läuft (pid {pid}, {:.1} s nach dem Öffnen)", now - t)),
                None => note(format!("Agent {slot} läuft (pid {pid})")),
            }
        }
    }

    /// Wann die Shell jedes lebenden Agenten gestartet ist (Unix-Sekunden).
    pub fn started(&mut self) -> BTreeMap<String, f64> {
        self.alive_slots();
        self.started.clone()
    }

    /// PID und Startzeit der Shell eines lebenden Agenten (`.wtpid`).
    pub fn shell_of(&mut self, slot: &str) -> Option<(u32, i64)> {
        self.alive_slots();
        self.shells.get(slot).copied()
    }

    /// Lebt die Shell mit dieser PID und Startzeit noch (oder trägt eine fremde die PID)?
    pub fn shell_alive(&self, pid: u32, created: i64) -> bool {
        self.fx.procs.process_start(pid).is_some_and(|start| wt::same_start(start as i64, created))
    }

    /// Vergebene Slot-Namen eines Blocks: lebende, angeforderte, die der Reserve (auch einer
    /// eben beendeten, deren Shell noch kommen kann) und die gehaltenen.
    pub(super) fn taken(&mut self, win: &str) -> Vec<String> {
        self.taken_but(win, None)
    }

    /// Wie [`Self::taken`]; `own` ist der eigene gehaltene Name eines Wiederöffnens.
    pub(super) fn taken_but(&mut self, win: &str, own: Option<&str>) -> Vec<String> {
        let mut taken = self.terminals(win);
        taken.extend(self.pending.keys().cloned());
        taken.extend(self.reserve.slot().map(String::from));
        taken.extend(self.reserve.doomed_slots().cloned());
        taken.extend(self.restarts.iter().filter(|(s, e)| !(e.again && Some(s.as_str()) == own)).map(|(s, _)| s.clone()));
        taken.extend(self.dropped_restarts.keys().cloned());
        taken.extend(self.held.iter().filter(|h| Some(h.as_str()) != own).cloned());
        taken
    }

    /// Die Namen, die das Deck für ein Fortsetzen oder Wiederherstellen frei hält.
    pub fn set_held(&mut self, held: BTreeSet<String>) {
        self.held = held;
    }

    /// Tote Pane-Shells seit dem letzten Aufruf (`deck_core::crash_resume`).
    pub fn drain_ended(&mut self) -> Vec<Ended> {
        self.alive_slots();
        std::mem::take(&mut self.ended)
    }

    pub fn terminals(&mut self, win: &str) -> Vec<String> {
        if !self.has(win) {
            return Vec::new();
        }
        let names: Vec<String> = self.alive_slots().into_keys().collect();
        wt::slots_of(win, &names)
    }
}
