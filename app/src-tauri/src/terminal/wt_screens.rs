//! Agentenfenster über einen Monitorwechsel retten (KVM, Dock, Aufwachen): die Lage je
//! Monitorsatz merken und danach wieder herstellen (`deck_core::screen_memory`).

use deck_core::arrange::Screen;
use deck_core::screen_memory::{self, Layout, Place, ScreenMemory, Shown, Step as ScreenStep, Target};
use deck_win::Hwnd;

use super::*;

/// Ohne Heben: höchstens so viele Züge, bis alle liegen (das erste Legen auf einem Monitor
/// mit anderer Skalierung trifft die Größe nicht).
const QUIET_ROUNDS: usize = 3;

pub(super) fn load(setup: &WtSetup) -> ScreenMemory {
    ScreenMemory::load(load_json(&setup.hosts_file.with_file_name(screen_memory::FILE)).as_ref())
}

fn screens_of(d: &dyn Desktop) -> Vec<Screen> {
    d.monitors()
        .into_iter()
        .map(|m| (m.device, (i64::from(m.work.left), i64::from(m.work.top), i64::from(m.work.right), i64::from(m.work.bottom)), m.scale))
        .collect()
}

/// Die Agentenfenster unter `slots`, jedes einmal, auch minimierte.
fn windows_of(d: &dyn Desktop, slots: &[String]) -> Vec<(String, Hwnd, bool)> {
    let mut out: Vec<(String, Hwnd, bool)> = Vec::new();
    for w in d.class_windows(wt::WINDOW_CLASS) {
        if let Some(slot) = wt::slot_from_title(Some(&w.title))
            && slots.contains(&slot)
            && !out.iter().any(|(s, ..)| *s == slot)
        {
            out.push((slot, w.hwnd, w.minimized));
        }
    }
    out
}

fn measure(d: &dyn Desktop, slots: &[String]) -> Layout {
    let mut places = BTreeMap::new();
    for (slot, h, minimized) in windows_of(d, slots) {
        let shown = match (minimized, d.is_maximized(h)) {
            (true, _) => Shown::Minimized,
            (_, true) => Shown::Maximized,
            _ => Shown::Open,
        };
        let rect = if shown == Shown::Open { d.frame_rect(h) } else { d.resting_rect(h) };
        if let Some(r) = rect {
            let rect = (i64::from(r.left), i64::from(r.top), i64::from(r.width()), i64::from(r.height()));
            places.insert(slot, Place { rect, shown, flat: d.is_flat(h) });
        }
    }
    Layout { places, front: wt_tiles::coverer(d, slots).is_none() }
}

fn to_rect((x, y, w, h): deck_core::arrange::Rect) -> Rect {
    Rect::from_xywh(x as i32, y as i32, w as i32, h as i32)
}

/// Auf dem Arbeiter-Thread: die Fenster nach [`screen_memory::plan`] legen.
fn arrange(d: &dyn Desktop, slots: &[String], source: &Layout, before: &Layout, hold: &FrameHold) {
    let screens = screens_of(d);
    // Windows minimiert die Fenster eines weggefallenen Monitors selbst. Weg bleibt nur,
    // wer es schon vorher war.
    let (wins, hidden): (Vec<_>, Vec<_>) = windows_of(d, slots)
        .into_iter()
        .partition(|(s, _, minimized)| !minimized || before.places.get(s).is_some_and(|p| p.shown != Shown::Minimized));
    for (slot, h, _) in &hidden {
        if let Some(p) = source.places.get(slot) {
            let _ = d.rest_at(*h, to_rect(p.rect));
        }
    }
    let hidden: Vec<String> = hidden.into_iter().map(|(s, ..)| s).collect();
    let open: Vec<String> = wins.iter().map(|(s, ..)| s.clone()).collect();
    let mut moves: Vec<(Hwnd, Option<Rect>)> = Vec::new();
    let mut maximize: Vec<Hwnd> = Vec::new();
    let mut tiled: Vec<Hwnd> = Vec::new();
    let mut back = 0;
    for (slot, target) in screen_memory::plan(&open, &hidden, source, before, &screens) {
        let Some((_, h, _)) = wins.iter().find(|(s, ..)| *s == slot) else { continue };
        let rect = match target {
            Target::Back(p) => {
                back += 1;
                let _ = d.set_shadow(*h, !p.flat);
                if p.shown == Shown::Maximized {
                    maximize.push(*h);
                }
                to_rect(p.rect)
            }
            Target::Cell(cell, scale) => {
                tiled.push(*h);
                wt_tiles::tile_rect(cell, scale)
            }
        };
        moves.push((*h, Some(rect)));
    }
    if moves.is_empty() {
        return;
    }
    note(format!("Monitore gewechselt (jetzt {}): {back} Chats an ihren alten Platz, {} ins Raster", screens.len(), moves.len() - back));
    wt_tiles::flatten(d, &tiled);
    if before.front {
        let _hold = Holding::start(hold);
        if let Err(e) = d.show_together(&moves, &|wait| crate::border_layers::catch_up(hold, wait)) {
            note(format!("Chats nach Monitorwechsel legen: {e}"));
        }
    } else {
        place_quietly(d, &moves, hold);
    }
    if !maximize.is_empty() {
        // Maximieren aktiviert das Fenster; die Tastatur gehört zurück, wo sie war.
        let fg = d.foreground();
        for h in maximize {
            let _ = d.toggle_maximize(h, false);
        }
        if let Some(w) = fg {
            let _ = d.focus(w.hwnd);
        }
    }
}

/// Legen, ohne die Fenster über andere zu heben: vor dem Wechsel lag etwas davor.
fn place_quietly(d: &dyn Desktop, moves: &[(Hwnd, Option<Rect>)], hold: &FrameHold) {
    let areas: Vec<Rect> = d.monitors().into_iter().map(|m| m.rect).collect();
    let curtain = d.curtain(&areas);
    let holding = Holding::start(hold);
    let wait = |t: Duration| match &curtain {
        Some(c) => c.wait(t),
        None => std::thread::sleep(t),
    };
    for (h, _) in moves {
        let _ = d.restore(*h);
    }
    for round in 0..QUIET_ROUNDS {
        // Der erste Zug legt auf den Pixel, wie `wt_tiles::tile`.
        let off: Vec<(Hwnd, Rect)> = moves
            .iter()
            .filter_map(|(h, t)| Some((*h, (*t)?)))
            .filter(|(h, t)| if round == 0 { d.frame_rect(*h) != Some(*t) } else { wt_tiles::needs_moving(d, &[(*h, *t)]) })
            .collect();
        if off.is_empty() {
            break;
        }
        for (h, t) in off {
            let _ = d.place(h, t);
        }
        if curtain.is_some() {
            wait(OPEN_PAINT);
        }
    }
    if curtain.is_some() {
        crate::border_layers::catch_up(hold, &wait);
    }
    drop(holding);
    if let Some(c) = curtain {
        c.lift();
    }
}

impl WtHost {
    /// Blick auf die Monitore: Lage merken, nach neuer Auflösung nachkacheln, nach einem
    /// Wechsel die Fenster dorthin legen, wo sie hingehören.
    pub(super) fn watch_screens(&mut self, now: f64) {
        let screens = screens_of(self.fx.desktop.as_ref());
        match self.memory.look(now, &screens) {
            ScreenStep::Nothing => {}
            ScreenStep::Retile => {
                note("Anzeige geändert (Auflösung oder Skalierung): Blöcke werden neu gekachelt");
                for win in self.hosts().into_keys() {
                    self.settle.retain(|(w, _)| *w != win);
                    self.settle.push((win, now));
                }
            }
            ScreenStep::Measure => {
                let d = self.fx.desktop.as_ref();
                let layout = measure(d, &self.on_grid());
                // Fiel beim Messen ein Monitor weg, zeigt die Messung schon das Durcheinander.
                if screens_of(d) == screens && self.memory.record(&screens, layout) {
                    let file = self.setup.hosts_file.with_file_name(screen_memory::FILE);
                    if let Err(e) = save_json(&file, &self.memory.to_json()) {
                        note(format!("Fensterplätze nicht gespeichert: {e}"));
                    }
                }
            }
            ScreenStep::Arrange { source, before } => {
                self.settle.clear();
                self.screen.clear();
                let (d, slots, hold) = (self.fx.desktop.clone(), self.on_grid(), self.frame_hold.clone());
                self.worker.run(move || arrange(d.as_ref(), &slots, &source, &before, &hold));
            }
        }
    }

    /// Lebende Agenten ohne die weggelegten.
    fn on_grid(&self) -> Vec<String> {
        self.alive.keys().filter(|s| !self.parked.contains(*s)).cloned().collect()
    }
}
