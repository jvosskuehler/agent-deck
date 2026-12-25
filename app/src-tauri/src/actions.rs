//! Was ein Klick auslöst (`deck/ui/actions.py`, Teile von `connect.py`): Fenster nach
//! vorn, Pane fokussieren, Agent anlegen und schließen, Modell/Effort/Modus setzen,
//! Sprung-Taste.

use deck_core::agent_flags::flags;
use deck_core::attention::next_slot;
use deck_core::claude::settings::{effort_label, read_values};
use deck_core::config::MODE_START;
use deck_core::slot_state::{clear_state, read_all, write_state};
use deck_core::status_model::mode_steps;
use deck_win::Hwnd;
use serde_json::Value;

use crate::applog::note;
use crate::deck::{AwaitNew, Deck};

impl Deck {
    /// Klick auf den Repo-Namen: die Fenster des Blocks nach vorn, bewusst ohne einen
    /// Agenten auszuwählen (der Kopf meint den Block). Kein Fenster → nichts.
    pub fn show_window(&mut self, win: &str) {
        if self.store.bindings.contains_key(win) {
            self.wt.raise_window(win);
        }
    }

    /// Klick auf eine Kachel: Auswahl setzen, eine ungelesene Antwort als gelesen
    /// markieren, das Fenster des Agenten nach vorn.
    pub fn focus_slot(&mut self, slot: &str) {
        let win = Deck::letter(slot);
        if !self.store.bindings.contains_key(&win) {
            return;
        }
        self.active_slot = Some(slot.to_string());
        self.mark_read(slot);
        self.wt.focus_pane(slot);
    }

    /// „ungelesen“ → idle, in der Datei (der Merker muss über den Takt hinaus halten).
    pub fn mark_read(&mut self, slot: &str) {
        self.mark_read_at(slot, crate::now());
    }

    /// Wie [`Deck::mark_read`], zur Zeit `now`. Auch eine Antwort, die nur das Deck als
    /// fertig erkannt hat (`deck_core::api_stop`): in der Datei steht dann noch die
    /// Meldung von vorher, unverändert seit dem letzten Takt.
    pub fn mark_read_at(&mut self, slot: &str, now: f64) {
        let file = read_all(&self.paths.state_dir);
        let field = |m: &std::collections::HashMap<String, deck_core::slot_state::SlotState>, k: &str| m.get(slot).and_then(|s| s.get(k)).cloned();
        let done = Some(serde_json::Value::from("done"));
        let shown_done = field(&self.states, "status") == done && field(&self.states, "ts") == field(&file, "ts");
        if field(&file, "status") == done || shown_done {
            let _ = write_state(&self.paths.state_dir, slot, "idle", now);
        }
    }

    /// ＋-Kachel: ein weiteres Claude-Terminal mit Modell und Effort aus den Einstellungen
    /// als `--model` und `--effort`. Ohne Modell im Deck (neue Installation, „Standard“)
    /// kein `--model`: dann gilt Claude Codes eigene Wahl. Startschalter schlagen alles: `--model` das zuletzt
    /// per /model gemerkte Modell, `--effort` den Wert, den `/effort` je Modell in
    /// settings.json merkt. Das globale `effortLevel` zählt seit Claude Code 2.1.3xx für
    /// aktuelle Modelle nicht mehr (nur noch als Altwert); ohne den Schalter startete am
    /// 2026-11-09 jeder neue Agent mit der Modell-Vorgabe medium.
    pub fn create_agent(&mut self, win: &str, now: f64) {
        if self.remote_mode() {
            return self.create_remote(win, now);
        }
        self.create_local(win, now);
    }

    /// ＋ in der eingestellten Umgebung, auch bei eingeschaltetem Remote-Modus.
    pub fn create_local(&mut self, win: &str, now: f64) {
        if !self.wt.has(win) {
            return;
        }
        let model = self.chosen_model();
        let args = flags(None, model.as_deref(), self.chosen_effort(), None);
        let accounts = self.account_list();
        let start = self.start_account(&accounts);
        let account = self.launch_account(&start, &accounts);
        if let Some(slot) = self.wt.create_agent(win, model.as_deref(), Some(&args), account.as_ref()) {
            self.forget_account_traces(&slot);
            self.note_started_in(&slot, None, win);
            self.store.set_slot_account(&slot, deck_core::account_rules::fresh(&start));
            self.await_slot(&slot, win, now);
        }
    }

    /// Auf einen eben gestarteten Agenten warten. Schnelle Klicks sammeln sich: jeder kommt in
    /// den Startmodus, die Tastatur bekommt der zuletzt angeklickte (`deck_core::open_batch::arrivals`).
    pub(crate) fn await_slot(&mut self, slot: &str, win: &str, now: f64) {
        let mut slots = self.await_new.take().map(|a| a.slots).unwrap_or_default();
        slots.push(slot.to_string());
        self.await_new = Some(AwaitNew { win: win.to_string(), slots, target: Some(slot.to_string()), ts: now });
    }

    /// Taste „Neuer Agent“ (`config::NEW_AGENT_HOTKEY`): wie das ＋ im Deck, und zwar im
    /// Block des zuletzt benutzten Agenten. Gibt es keinen, im Heimat-Block, sonst im
    /// ersten Block der Anzeige.
    pub fn create_agent_here(&mut self, now: f64) {
        match self.block_here() {
            Some(win) => self.create_agent(&win, now),
            None => note("Neuer-Agent-Taste: kein Block offen, nichts gestartet"),
        }
    }

    /// Der Block des zuletzt benutzten Agenten, sonst der Heimat-Block, sonst der erste
    /// der Anzeige; nur ein verbundener.
    pub(crate) fn block_here(&self) -> Option<String> {
        let of_slot = |slot: &String| slot.chars().take(1).collect::<String>();
        self.active_slot
            .iter()
            .map(of_slot)
            .chain(self.home_win.clone())
            .chain(self.shown_slots.iter().map(of_slot))
            .chain(self.wt.blocks().into_iter().map(|(w, _)| w))
            .find(|w| self.wt.has(w))
    }

    /// Vollbild-Taste (`config::FULLSCREEN_HOTKEY`): der Agent, dessen Fenster vorn ist,
    /// füllt seinen Monitor; nochmal gedrückt geht er zurück an seinen Platz im Raster. Ist
    /// kein Agent vorn, holt die Taste den zuletzt benutzten maximiert nach vorn (dann nie
    /// zurück: wer ihn nicht sieht, will ihn sehen).
    pub fn toggle_fullscreen(&mut self) {
        let front = self.wt.slot_in_front();
        let may_restore = front.is_some();
        let Some(slot) = front.or_else(|| self.active_slot.clone()) else {
            note("Vollbild-Taste: kein Agent vorn und keiner zuletzt benutzt");
            return;
        };
        if !self.wt.toggle_maximize(&slot, may_restore) {
            note(format!("Vollbild-Taste: {slot} lebt nicht"));
        }
    }

    /// Sprung-Taste: das Pane, das am längsten wartet; steht man schon bei einem
    /// Wartenden, der nächste (reihum). Wartet niemand, passiert nichts. Zählt der Stand
    /// des letzten Takts, nicht die Dateien: eine abgelehnte Rückfrage steht dort noch als
    /// `waiting` (`deck_core::query_end`).
    pub fn jump_to_waiting(&mut self) {
        if let Some(slot) = next_slot(&self.states, &self.shown_slots, self.active_slot.as_deref()) {
            self.focus_slot(&slot);
        }
    }

    /// Taste „alle nach vorn“ (`config::FRONT_HOTKEYS`): jedes Agentenfenster in Windows
    /// Terminal als Raster auf den Monitor unter `cursor`, über alle anderen Fenster,
    /// aber ohne Tastatur: die bleibt, wo sie war. Liegen sie schon alle offen und frei
    /// (kein fremdes Fenster verdeckt eines, egal wer die Tastatur hat), verschwinden sie
    /// wieder (minimiert), und es geht zurück in das Fenster, aus dem man kam
    /// (`deck_core::front`). Verdeckt sie etwas, etwa ein Browser, den ein Agent geöffnet
    /// hat, holt die Taste sie erst nach vorn. So lassen sie sich ein- und ausblenden.
    /// Liegen sie offen, aber auf einem anderen Monitor als die Maus, zieht die Taste sie
    /// herüber, statt sie zu verstecken (seit 12.11.2026): ein Druck statt zweien.
    pub fn bring_all_front(&mut self, cursor: Option<(i32, i32)>) {
        let slots = self.shown_slots.clone();
        let fg = self.desktop.foreground().filter(|w| w.pid != std::process::id());
        let on_agent = fg.is_some() && self.wt.slot_in_front().is_some();
        let open = self.wt.all_open(&slots) && self.wt.coverer(&slots).is_none();
        let moving = open && !self.wt.on_cursor_monitor(&slots, cursor);
        let hide = open && !moving;
        let desktop = self.desktop.clone();
        // Ein Agent ist kein Ausgangspunkt: er wird beim Verstecken selbst minimiert.
        let origin = fg.filter(|_| !on_agent).map(|w| w.hwnd.0);
        // Herüberziehen aus einem Agenten heraus lässt den Rückweg, wie er war.
        let back = if moving && origin.is_none() {
            None
        } else {
            self.front_toggle.press(origin, hide, |h| desktop.is_alive(Hwnd(h)))
        };
        if hide {
            self.wt.hide_all(&slots, back.map(Hwnd));
            return;
        }
        self.wt.front_all(&slots, cursor);
    }

    /// Einen Agenten schließen; hing ein worktree daran, wird er mit abgeräumt.
    pub fn close_agent(&mut self, slot: &str) {
        if !self.wt.has(&Deck::letter(slot)) {
            return;
        }
        if self.wt.close_agent(slot) {
            self.remember_closed(slot, crate::now());
            self.cleanup_worktrees(slot);
            self.end_remote(slot);
            if self.store.tickets.remove(slot).is_some() {
                self.store.save_tickets();
            }
            self.clear_found_ticket(slot);
            self.forget_slot(slot);
            if self.active_slot.as_deref() == Some(slot) {
                self.active_slot = None;
            }
        }
    }

    /// Die Spuren eines geschlossenen Agenten tilgen: Slot-Namen werden recycelt,
    /// ein späterer Agent darf Modus, Vormerkung und Status nicht erben.
    pub fn forget_slot(&mut self, slot: &str) {
        self.slot_mode.remove(slot);
        self.mode_ts.remove(slot);
        self.store.set_slot_account(slot, None);
        self.acc.model.drop_slot(slot);
        self.forget_account_traces(slot);
        self.restore.started_in.remove(slot);
        clear_state(&self.paths.state_dir, slot);
    }

    /// Was das Deck sich zum Konto eines Slots im Kopf gemerkt hat (nicht den Eintrag in
    /// `slot_account.json`): ein neuer Agent unter demselben Namen erbt nichts davon.
    pub fn forget_account_traces(&mut self, slot: &str) {
        // Auch ein Umzug, der noch läuft: sonst käme der Agent nach dem Schließen als
        // „zweiter Versuch“ wieder.
        self.acc.moves.retain(|m| m.slot != slot);
        self.wt.finish_restart(slot);
        self.acc.carry.remove(slot);
        self.acc.sessions.remove(slot);
        self.acc.stopping.remove(slot);
        self.acc.unconfirmed.remove(slot);
        self.acc.forced.remove(slot);
        self.acc.blocked.remove(slot);
        self.acc.retry_after.remove(slot);
        self.acc.waits.clear(slot, 0.0);
        self.acc.landed.retain(|l| l.slot != slot);
    }

    /// Permission-Modus eines Slots per Shift+Tab setzen. `current` = angenommener
    /// Ist-Index; `None` → gemerkter Modus bzw. Startmodus. `false` nur, wenn das Senden
    /// scheiterte (dann nicht gemerkt).
    pub fn set_slot_mode(&mut self, slot: &str, target: &str, cycle: &[String], current: Option<usize>) -> bool {
        let remembered = current.or_else(|| self.slot_mode.get(slot).copied());
        let Some((steps, tgt)) = mode_steps(remembered, target, cycle, MODE_START) else { return false };
        if steps > 0 && !self.wt.key(slot, "shift-tab", steps as u32) {
            return false;
        }
        self.slot_mode.insert(slot.to_string(), tgt);
        true
    }

    /// Kontextmenü „Model“: `/model <wert>` an den Agenten.
    pub fn set_slot_model(&mut self, slot: &str, value: &str) {
        if !self.wt.has(&Deck::letter(slot)) {
            return;
        }
        self.active_slot = Some(slot.to_string());
        self.wt.send_text(slot, &format!("/model {value}"), false);
    }

    /// Kontextmenü „Effort“: `/effort <level>` und den Wert merken (die statusLine meldet
    /// für xhigh UND ultracode nur `xhigh`).
    pub fn set_slot_effort(&mut self, slot: &str, label: &str) {
        if !self.wt.has(&Deck::letter(slot)) {
            return;
        }
        let level = label.to_lowercase();
        self.active_slot = Some(slot.to_string());
        self.wt.send_text(slot, &format!("/effort {level}"), false);
        self.store.effort.insert(slot.to_string(), level);
        self.store.save_effort();
    }

    /// Kontextmenü „Mode“.
    pub fn menu_set_mode(&mut self, slot: &str, target: &str) {
        if !self.wt.has(&Deck::letter(slot)) {
            return;
        }
        self.active_slot = Some(slot.to_string());
        let cycle = self.mode_cycle();
        self.set_slot_mode(slot, target, &cycle, None);
    }

    /// Einen Block vergessen: Bindung und Windows-Terminal-Eintrag. Laufende Agenten
    /// bleiben offen.
    pub fn forget_window(&mut self, win: &str) {
        self.wt.forget(win);
        if self.store.bindings.remove(win).is_some() {
            self.store.save_bindings();
        }
    }

    /// Neue Kartenreihenfolge eines Blocks (nur bei echter Änderung speichern).
    pub fn reorder_tiles(&mut self, win: &str, slots: Vec<String>) {
        if self.store.order.get(win) != Some(&slots) {
            self.store.order.insert(win.to_string(), slots.clone());
            self.store.save_order();
        }
        // Die Karten liegen wie die Fenster, also zieht der Bildschirm nach. Sonst holte
        // die gemessene Lage die Karte im nächsten Takt zurück.
        self.wt.retile_in(win, &slots);
    }

    /// Ein Chat wurde im Raster umgesetzt: Karten und gespeicherte Reihenfolge folgen wie nach
    /// dem Ziehen im Panel. `rows`: die Reihen, in denen die Fenster gleich liegen.
    pub fn move_in_grid(&mut self, win: &str, lying: &[String], rows: Vec<Vec<String>>) {
        let saved = self.store.order.get(win).cloned().unwrap_or_default();
        let live = self.wt.terminals(win);
        self.reorder_tiles(win, deck_core::grid_move::cards_after_move(lying, &saved, &live));
        self.wt.expect_rows(win, rows);
    }

    /// Neue Blockreihenfolge. Gemerkt werden REPO-Namen (der Buchstabe wird beim
    /// Schließen neu vergeben), eingewebt statt vorangestellt: geschlossene Repos
    /// behalten ihren Platz.
    pub fn reorder_blocks(&mut self, letters: &[String]) {
        let keys: Vec<String> = letters.iter().map(|w| self.store.bindings.get(w).cloned().unwrap_or_else(|| w.clone())).collect();
        let merged = deck_core::ordering::merge_visible(&self.store.win_order, &keys);
        if merged != self.store.win_order {
            self.store.win_order = merged;
            self.store.save_win_order();
        }
    }

    /// Der im Deck gewählte Effort als Label (`high`, `Ultracode` …). `None`, solange in
    /// settings.json keiner steht: dann startet der Agent ohne `--effort`, statt den
    /// Rückfall der Anzeige (xhigh) aufgezwungen zu bekommen.
    pub(crate) fn chosen_effort(&self) -> Option<&'static str> {
        let cur = read_values(&self.paths.claude_settings);
        let set = cur.effort.as_ref().and_then(Value::as_str);
        (set.is_some() || cur.ultracode).then(|| effort_label(set, cur.ultracode))
    }

    /// Modell neuer Agenten aus `deck_settings.json` (`model`); `None` = ohne `--model`.
    pub(crate) fn chosen_model(&self) -> Option<String> {
        deck_core::deck_settings::model(&self.store.settings)
    }

    /// Ein Wert aus `deck_settings.json` als Text (leer = fehlt).
    pub fn setting_str(&self, key: &str) -> Option<String> {
        self.store.settings.get(key).and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty()).map(String::from)
    }
}
