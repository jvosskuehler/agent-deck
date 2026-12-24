//! Wo die Fenster eines Blocks liegen: messen, nachkacheln, der Platz des nächsten.

use super::*;

/// Nach einem Wechsel im Raster wird so oft (s danach) noch einmal nachgelegt. Ein
/// frisches Fenster setzt seine Größe manchmal selbst noch einmal (Anfangsgröße in ganzen
/// Zeichen, DPI-Wechsel, Rand weg): ohne Nachlegen bliebe es dann ein paar Pixel zu klein.
pub(super) const SETTLE_AFTER_S: [f64; 2] = [1.0, 3.0];

/// So lange gilt die gemessene Fensterlage (s). Ein Blick kostet ein EnumWindows.
pub(super) const SCREEN_CACHE_S: f64 = 0.5;

impl WtHost {
    /// Beim nächsten Kacheln dieses Blocks gilt `order` (ein aus der Ablage geholtes Fenster
    /// soll an seinem Landeplatz liegen, nicht hinten).
    pub fn retile_as(&mut self, win: &str, order: Vec<String>) {
        self.next_order.insert(win.to_string(), order);
        self.alive_ts = -1.0;
    }

    /// Hat ein Monitor eine neue Auflösung oder Skalierung, liegen die Fenster an ihren
    /// alten Pixeln: dann jeden Block gleich einmal nachkacheln (unter dem Vorhang, wie
    /// jeder Umzug). Ein Monitor mehr oder weniger zählt nicht ([`resized_in_place`]).
    ///
    /// [`resized_in_place`]: deck_core::arrange::resized_in_place
    pub(super) fn watch_screens(&mut self, now: f64) {
        let screens: Vec<deck_core::arrange::Screen> = self
            .fx
            .desktop
            .monitors()
            .into_iter()
            .map(|m| (m.device, (i64::from(m.work.left), i64::from(m.work.top), i64::from(m.work.right), i64::from(m.work.bottom)), m.scale))
            .collect();
        if deck_core::arrange::resized_in_place(&self.screens, &screens) {
            note("Anzeige geändert (Auflösung oder Skalierung): Blöcke werden neu gekachelt");
            for win in self.hosts().into_keys() {
                self.settle.retain(|(w, _)| *w != win);
                self.settle.push((win, now));
            }
        }
        self.screens = screens;
    }

    /// Fällige Nachlege-Durchgänge: jeden Block in seiner jetzigen Reihenfolge noch einmal
    /// kacheln. Wer schon liegt, wo er soll, bleibt unberührt liegen (gleiche Lage).
    pub(super) fn settle_due(&mut self, now: f64, names: &[String]) {
        // Startet im Block gerade ein Agent neu (`wt_restart.rs`), fehlt sein Fenster: jetzt
        // nachgelegt, rückten die übrigen in seine Lücke. Der Durchgang wartet so lange.
        let busy: BTreeSet<String> = self.restarts.keys().map(|s| s.chars().take(1).collect()).collect();
        let due: BTreeSet<String> = self.settle.iter().filter(|(w, t)| *t <= now && !busy.contains(w)).map(|(w, _)| w.clone()).collect();
        if due.is_empty() {
            return;
        }
        self.settle.retain(|(w, t)| *t > now || busy.contains(w));
        for win in due {
            let live = wt::slots_of(&win, names);
            if live.is_empty() {
                continue;
            }
            let (d, hold, parked) = (self.fx.desktop.clone(), self.frame_hold.clone(), self.parked_now.clone());
            self.screen.remove(&win);
            self.worker.run(move || {
                let live = open::tile_now(d.as_ref(), &win, &live, &parked);
                let lying: Vec<String> = wt_tiles::screen_rows(d.as_ref(), &live).concat();
                let order = deck_core::arrange::keep_order(&lying, &live, None);
                // Muss doch noch ein Fenster umziehen, dann wie jeder Umzug unter dem Vorhang.
                retile_veiled(d.as_ref(), &order, &hold);
            });
        }
    }

    /// Ein eben aufgegangenes Fenster vermessen, bevor das Raster es anfasst: aus der
    /// angeforderten Zeichenzahl und seiner Größe folgt die Zelle, und das nächste
    /// Fenster geht pixelgenau in Kachelgröße auf.
    pub(super) fn measure_cell(&mut self, alive: &BTreeMap<String, u32>) {
        let fresh: Vec<String> = self.spots.keys().filter(|s| alive.contains_key(*s)).cloned().collect();
        for slot in fresh {
            let Some(spot) = self.spots.remove(&slot) else { continue };
            let d = self.fx.desktop.as_ref();
            let Some(h) = wt_tiles::hwnd_of(d, &slot) else { continue };
            let Some(r) = d.frame_rect(h) else { continue };
            let Some(cell) = wt::learn_cell(&spot, (i64::from(r.width()), i64::from(r.height())), d.scale_of(h)) else { continue };
            if cell != self.cell {
                self.cell = cell;
                let _ = save_json(&self.setup.hosts_file.with_file_name(CELL_FILE), &serde_json::json!({"w": cell.0, "h": cell.1}));
            }
        }
        let pending = &self.pending;
        self.spots.retain(|n, _| pending.contains_key(n));
    }

    /// Wo das nächste Fenster dieses Blocks aufgehen soll: in der Kachel, die ihm das
    /// Raster gleich gibt ([`wt_tiles::next_tile`]). Dazu die liegenden Agenten in
    /// Kachel-Reihenfolge und wie viele angeforderte vor ihm dran sind: damit rückt
    /// [`Self::create_agent`] sie vorab beiseite. Spot `None` = ohne Vorgabe öffnen.
    pub(super) fn next_spot(&mut self, win: &str) -> (Option<(wt::Spot, Rect)>, Vec<String>, Vec<String>) {
        let live = self.terminals(win);
        let mut order: Vec<String> = self.screen_rows(win).0.concat();
        order.extend(live.into_iter().filter(|s| !order.contains(s)).collect::<Vec<_>>());
        let mut ahead: Vec<String> =
            self.pending.keys().filter(|n| wt::split_slot(n).is_some_and(|(w, _)| w == win)).cloned().collect();
        ahead.sort();
        let spot = wt_tiles::next_tile(self.fx.desktop.as_ref(), &order, ahead.len()).map(|(r, scale)| {
            let sp = wt::spot((i64::from(r.left), i64::from(r.top), i64::from(r.width()), i64::from(r.height())), scale, self.cell);
            (sp, r)
        });
        (spot, order, ahead)
    }

    /// Wie die Fenster der Agenten dieses Blocks auf dem Bildschirm liegen, als Reihen
    /// ([`wt_tiles::screen_rows`]), dazu wie viele auf dem Monitor nebeneinander passen
    /// ([`wt_tiles::screen_cols`]). Danach legt das Deck seine Karten und die ＋-Karte.
    pub fn screen_rows(&mut self, win: &str) -> (Vec<Vec<String>>, u32) {
        let now = (self.clock)();
        if let Some((ts, rows, cols)) = self.screen.get(win)
            && (0.0..SCREEN_CACHE_S).contains(&(now - ts))
        {
            return (rows.clone(), *cols);
        }
        let slots = self.terminals(win);
        let rows = if slots.is_empty() { Vec::new() } else { wt_tiles::screen_rows(self.fx.desktop.as_ref(), &slots) };
        let cols = wt_tiles::screen_cols(self.fx.desktop.as_ref(), &rows);
        self.screen.insert(win.to_string(), (now, rows.clone(), cols));
        (rows, cols)
    }

    /// Die freie Kachel neben den Fenstern dieses Blocks ([`crate::wt_gap::gap`]), mit den
    /// Fenstern in der Reihenfolge, in der sie gerade liegen.
    pub fn gap(&mut self, win: &str) -> Option<crate::wt_gap::Gap> {
        let order: Vec<String> = self.screen_rows(win).0.concat();
        if order.is_empty() {
            return None;
        }
        crate::wt_gap::gap(self.fx.desktop.as_ref(), &order)
    }

    /// Nach dem Umsortieren im Deck: die Fenster in der neuen Reihenfolge neu kacheln,
    /// damit der Bildschirm der Karte folgt (und nicht die Karte zurückspringt).
    pub fn retile_in(&mut self, win: &str, order: &[String]) {
        let live = self.terminals(win);
        let slots: Vec<String> = order.iter().filter(|s| live.contains(s)).cloned().collect();
        if slots.is_empty() {
            return;
        }
        let (rows, cols) = self.screen_rows(win);
        let lying = rows.concat();
        let shown: Vec<String> = slots.iter().filter(|s| lying.contains(s)).cloned().collect();
        match deck_core::arrange::rows_like(&rows, &shown) {
            Some(rows) => {
                self.screen.insert(win.to_string(), ((self.clock)(), rows, cols));
            }
            None => {
                self.screen.remove(win);
            }
        }
        let (d, hold, parked, win) = (self.fx.desktop.clone(), self.frame_hold.clone(), self.parked_now.clone(), win.to_string());
        self.worker.run(move || {
            // Ein Fenster, das eben erst aufging, gehört mit dazu: hinten an.
            let slots = open::tile_now(d.as_ref(), &win, &slots, &parked);
            let plan = wt_tiles::tile_plan(d.as_ref(), &slots, 0);
            if !wt_tiles::only_moves(d.as_ref(), &plan) {
                retile_veiled(d.as_ref(), &slots, &hold);
                return;
            }
            // Umsortieren tauscht Plätze gleich großer Kacheln: kein Terminal muss neu
            // zeichnen, die Fenster springen im selben Bild (gemessen 24.11.2026 mit
            // tools/probe, auch unter Last). Ein Vorhang kostete hier nur Zeit (280 → 680 ms
            // bis zur Ruhe). Ringe und Schatten warten, bis alle liegen, und ziehen dann in
            // einem Schritt nach, statt jedem Fenster einzeln.
            let _hold = Holding::start(&hold);
            wt_tiles::tile(d.as_ref(), &slots, 0);
        });
    }

    /// Die Reihen, in denen die Fenster dieses Blocks gleich liegen werden. Mitten im Umlegen
    /// gemessen stünden zwei in einer Kachel, und das Panel zeigte kurz falsche Reihen.
    pub fn expect_rows(&mut self, win: &str, rows: Vec<Vec<String>>) {
        let cols = self.screen_rows(win).1;
        self.screen.insert(win.to_string(), ((self.clock)(), rows, cols));
    }
}
