//! Standby-Ablage: Agentenfenster an den Rand weglegen (`deck_core::standby`).
//!
//! Hier stehen der Zustand, der Zeiger-Takt und die Eingriffe: ein weggelegtes Fenster wird
//! versteckt (`Desktop::set_visible`), das Raster rückt von selbst zusammen, weil der Host
//! geparkte Slots nicht mehr kachelt (`WtHost::set_parked`). Gezeichnet wird auf einer
//! festen Bühne über der Arbeitsfläche des Agentenmonitors (Fenster `standby`): sie klickt
//! durch, außer der Zeiger steht auf einer Marke, der Karte oder dem Griff, und nie, wenn er
//! auf einem Fenster des Decks steht (`standby_grip.rs`).
//!
//! Druck, Klick und Doppelklick: `standby_press.rs`. Ziehen: `standby_drag.rs`. Zurück ins
//! Raster: `standby_return.rs`. Vorschau des Chats: `standby_peek.rs`. Weglegen per Taste:
//! `standby_park.rs`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use deck_core::dock::Area;
use deck_core::paths::{load_json, save_json};
use deck_core::standby::{self, Hover, Parked, Side};
use deck_core::standby_grip::{GripRest, grip_step};
use deck_core::standby_press::Tap;
use deck_core::standby_view::{self, DragScene, Scene, SlotInfo, StandbyView};
use deck_core::wt::{WINDOW_CLASS, slot_from_title};
use deck_win::effects::Desktop;
use deck_win::thumbs::Thumbs;
use deck_win::{Hwnd, Rect};
use tauri::{AppHandle, Emitter};

use crate::applog::note;
use crate::native;
use crate::standby_grip::Covers;
use crate::state::{lock, shared};
use crate::ui_windows::{STANDBY, raw_hwnd};
use crate::worker::Worker;

/// Takt des Zeigers (ms): die Marken sollen ohne spürbare Pause ausfahren.
const TICK_MS: u64 = 16;
/// So oft (in Takten) werden Fenster und Monitor neu vermessen.
const SCAN_EVERY: u32 = 24;

/// Stetige Sekunden seit dem Start, für Ruhezeit und Doppelklick (die Uhr von Windows
/// darf springen, diese nicht).
pub fn mono() -> f64 {
    static T0: OnceLock<Instant> = OnceLock::new();
    T0.get_or_init(Instant::now).elapsed().as_secs_f64()
}

pub fn area(r: Rect) -> Area {
    Area::new(r.left, r.top, r.right, r.bottom)
}

pub fn rect(a: Area) -> Rect {
    Rect::new(a.left, a.top, a.right, a.bottom)
}

pub struct StandbyCtl {
    pub enabled: bool,
    pub parked: Parked,
    file: PathBuf,
    pub hover: Hover,
    pub drag: Option<DragScene>,
    grip: Option<(String, Area)>,
    grip_rest: GripRest,
    pub(crate) info: BTreeMap<String, SlotInfo>,
    /// Arbeitsfläche und Skalierung des Monitors, auf dem die Agenten liegen.
    pub work: Area,
    pub scale: f64,
    stage: isize,
    /// Fläche der Bühne, für die ihre Klickfläche zuletzt angelegt wurde (`native::refresh_hit_area`).
    hit_area: Option<Area>,
    last: Option<StandbyView>,
    /// Sichtbare, nicht geparkte Agentenfenster (Slot, Fenster, sichtbare Fläche).
    pub wins: Vec<(String, Hwnd, Area)>,
    ticks: u32,
    /// Slot, dessen Fenster gerade für die Vorschau gezeigt ist.
    pub peek: Option<String>,
    pub english: bool,
    /// Letzter Druck auf Marke oder Karte, der zum Doppelklick werden kann.
    pub last_tap: Option<Tap>,
    /// Slot, der gerade ins Raster zurückfliegt (`standby_return.rs`).
    pub returning: Option<String>,
    pub thumbs: Thumbs,
    pub worker: Arc<Worker>,
}

impl StandbyCtl {
    pub fn new(app_dir: &std::path::Path, enabled: bool, english: bool) -> StandbyCtl {
        let file = app_dir.join(standby::FILE);
        StandbyCtl {
            enabled,
            parked: Parked::load(load_json(&file)),
            file,
            hover: Hover::default(),
            drag: None,
            grip: None,
            grip_rest: GripRest::default(),
            info: BTreeMap::new(),
            work: Area::new(0, 0, 1920, 1040),
            scale: 1.0,
            stage: 0,
            hit_area: None,
            last: None,
            wins: Vec::new(),
            ticks: 0,
            peek: None,
            english,
            last_tap: None,
            returning: None,
            thumbs: Thumbs::start(),
            worker: Arc::new(Worker::spawn("standby")),
        }
    }

    pub fn save(&self) {
        if let Ok(v) = serde_json::to_value(&self.parked)
            && let Err(e) = save_json(&self.file, &v)
        {
            note(format!("Ablage nicht gespeichert: {e}"));
        }
    }

    pub fn status_of(&self, slot: &str) -> deck_core::view::Status {
        self.info.get(slot).and_then(|i| i.status).unwrap_or(deck_core::view::Status::Idle)
    }

    /// Fenster und Monitor neu vermessen: die Bühne liegt über der Arbeitsfläche des
    /// Monitors, auf dem das Fenster mit der kleinsten Nummer liegt (wie das Raster).
    fn scan(&mut self, d: &dyn Desktop) {
        let mut wins: Vec<(String, Hwnd, Area)> = Vec::new();
        for w in d.class_windows(WINDOW_CLASS) {
            let Some(slot) = slot_from_title(Some(&w.title)) else { continue };
            if w.minimized || self.parked.contains(&slot) || wins.iter().any(|(s, ..)| *s == slot) {
                continue;
            }
            if let Some(r) = d.frame_rect(w.hwnd) {
                wins.push((slot, w.hwnd, area(r)));
            }
        }
        let mons = d.monitors();
        // Ein Fenster, das gerade gezogen wird, liegt außerhalb aller Monitore: es zählt nicht.
        let on_screen = |a: &Area| mons.iter().any(|m| m.rect.contains((a.left + a.right) / 2, (a.top + a.bottom) / 2));
        let anchor = wins.iter().filter(|(_, _, a)| on_screen(a)).min_by_key(|(s, ..)| deck_core::wt::split_slot(s)).map(|(_, _, a)| *a);
        let mon = anchor
            .and_then(|a| mons.iter().find(|m| m.rect.contains((a.left + a.right) / 2, (a.top + a.bottom) / 2)))
            .or_else(|| mons.iter().find(|m| m.rect == rect(self.work) || m.work == rect(self.work)))
            .or_else(|| mons.iter().find(|m| m.primary))
            .or(mons.first());
        if let Some(m) = mon {
            self.work = area(m.work);
            self.scale = m.scale;
        }
        self.wins = wins;
    }

    /// Griff nach dem Zeiger: erst nach dem Ruhen in einer freien Griffzone. Mit gedrückter
    /// Taste beginnt keine Frist (so zieht man Fenster an der Titelleiste); ein gezeigter
    /// Griff bleibt beim Druck stehen, der Druck gilt ihm.
    fn grip_tick(&mut self, d: &dyn Desktop, covers: &Covers, p: (i32, i32), button: bool) {
        let free = crate::standby_grip::free_zone_at(&self.wins, self.scale, d, covers, p);
        let free = free.filter(|_| !button || self.grip_rest.shown);
        self.grip_rest = grip_step(&self.grip_rest, free.as_ref().map(|(s, _)| s.as_str()), p, mono(), self.scale);
        self.grip = free.filter(|_| self.grip_rest.shown);
    }

    /// Hat die Bühne eine neue Größe (Start, Monitor- oder Skalierungswechsel), ihre
    /// Klickfläche mitziehen: sonst fallen Klicks auf Marken außerhalb der alten Fläche durch.
    fn keep_hit_area(&mut self) {
        let Some(r) = native::rect_of(self.stage).filter(|_| native::is_visible(self.stage)) else { return };
        if self.hit_area == Some(r) {
            return;
        }
        native::refresh_hit_area(self.stage);
        self.hit_area = Some(r);
        note(format!("Ablage: Klickfläche auf {}×{} bei {},{} angelegt", r.width(), r.height(), r.left, r.top));
    }

    fn no_grip(&mut self) {
        self.grip = None;
        self.grip_rest = GripRest::default();
    }

    pub fn view(&self, now: f64) -> StandbyView {
        standby_view::build(&Scene {
            parked: &self.parked,
            hover: &self.hover,
            drag: self.drag.as_ref(),
            returning: self.returning.as_deref(),
            grip: self.grip.as_ref().map(|(s, a)| (s.as_str(), *a)),
            work: self.work,
            scale: self.scale,
            now,
            english: self.english,
            info: &self.info,
        })
    }

    /// Ansicht senden, wenn sie sich geändert hat.
    pub fn push(&mut self, app: &AppHandle) {
        let v = self.view(crate::now());
        if self.last.as_ref() != Some(&v) {
            let _ = app.emit("deck://standby", &v);
            self.last = Some(v);
        }
    }

    /// Einen Slot aus der Ablage nehmen und festhalten, wie lange er lag und wie sein Cache
    /// dabei stand (`standby_stats.jsonl`, eine Zeile je Rückkehr). Daraus lässt sich nach
    /// ein paar Wochen ablesen, ob sich Schlafenlegen oder Warmhalten gelohnt hätte. Nur
    /// Slot, Seite, Dauer und Cache-Stand, nichts aus dem Chat.
    pub fn take_back(&mut self, slot: &str) -> bool {
        let side = self.parked.side_of(slot);
        let since = self.parked.since.get(slot).copied();
        if !self.parked.unpark(slot) {
            return false;
        }
        self.save();
        let now = crate::now();
        let line = serde_json::json!({
            "ts": now,
            "slot": slot,
            "side": side.map(|s| s.as_str()),
            "lain_s": since.map(|t| (now - t).round()),
            "cache": self.info.get(slot).and_then(|i| i.cache.clone()),
        });
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(self.file.with_file_name("standby_stats.jsonl")) {
            let _ = writeln!(f, "{line}");
        }
        true
    }

    /// Mitte (y) des Platzes von `slot` in der Spalte von `side`, läge er dort.
    pub fn place_center(&self, side: Side, slot: &str) -> i32 {
        let n = self.parked.list(side).iter().filter(|s| *s != slot).count() + 1;
        standby::mark_center(self.work, self.parked.index_with(side, slot), n, self.scale)
    }
}

/// Die geparkten Slots (für den Takt des Decks: sie stehen nicht mehr als Kachel im Deck).
pub fn parked_set(app: &AppHandle) -> BTreeSet<String> {
    let s = shared(app);
    let c = lock(&s.standby);
    if c.enabled { c.parked.all() } else { BTreeSet::new() }
}

/// Dem Host sagen, wer geparkt ist (er kachelt sie nicht), und den Takt anstoßen.
pub fn sync_host(app: &AppHandle) {
    let shelf = Shelf::of(app);
    shelf.hand_to(&mut lock(&shared(app).deck));
    crate::poll::nudge(app);
}

static SHELF_SEQ: AtomicU64 = AtomicU64::new(0);

/// Wer liegt, für das Deck. Wird gelesen, bevor das Deck gesperrt wird: nie beide zugleich.
pub(crate) struct Shelf {
    /// Laufende Nummer: von zwei Ständen, die sich auf dem Weg zum Deck überholen, gilt der neuere.
    seq: u64,
    all: BTreeSet<String>,
    resting: std::collections::HashSet<String>,
    sides: BTreeMap<String, Side>,
}

impl Shelf {
    pub(crate) fn of(app: &AppHandle) -> Shelf {
        let s = shared(app);
        let c = lock(&s.standby);
        let seq = SHELF_SEQ.fetch_add(1, Ordering::SeqCst) + 1;
        if !c.enabled {
            return Shelf { seq, all: BTreeSet::new(), resting: Default::default(), sides: BTreeMap::new() };
        }
        let sides = Side::BOTH.into_iter().flat_map(|side| c.parked.list(side).iter().map(move |s| (s.clone(), side))).collect();
        Shelf { seq, all: c.parked.all(), resting: c.parked.list(Side::Right).iter().cloned().collect(), sides }
    }

    /// Der Host kachelt sie nicht, und wer rechts liegt, zieht nicht aufs neue Konto um
    /// (sein neues Fenster ginge sonst sichtbar auf, für einen Chat, der nur wartet). Die
    /// Seiten merkt sich das Abbild für das Wiederherstellen.
    pub(crate) fn hand_to(self, deck: &mut crate::deck::Deck) {
        if self.seq < deck.shelf_seq {
            return;
        }
        deck.shelf_seq = self.seq;
        deck.wt.set_parked(self.all);
        deck.wt.follow_parking();
        deck.acc.resting = self.resting;
        deck.restore.sides = self.sides;
    }
}

/// Beim Start: Bühne merken, dem Host den Bestand geben, Zeiger-Takt starten. Ein
/// geparktes Fenster, das noch sichtbar ist (Absturz mitten im Ziehen), wird versteckt.
/// Ohne Schalter kommt zurück, was noch in der Ablage liegt (`standby_rescue.rs`).
pub fn start(app: &AppHandle) {
    let s = shared(app);
    let d = s.desktop.clone();
    {
        let mut c = lock(&s.standby);
        if !c.enabled {
            // Ohne Ablage auch keine Regel für die Agenten.
            let _ = std::fs::remove_file(c.file.with_file_name(deck_core::paths::STANDBY_RULE_FILE));
            if let Some(shown) = crate::standby_rescue::release_all(d.as_ref(), &mut c.parked) {
                c.save();
                note(format!("Ablage aus, aber noch belegt: {shown} Fenster wieder gezeigt, Ablage geleert"));
            }
            return;
        }
        c.stage = raw_hwnd(app, STANDBY);
        // Mit dieser Datei gibt `deck-report` neuen Sitzungen die Regel zum Fortschritt mit.
        let _ = std::fs::write(c.file.with_file_name(deck_core::paths::STANDBY_RULE_FILE), b"");
        for slot in c.parked.all() {
            if let Some(h) = crate::wt_tiles::hwnd_of(d.as_ref(), &slot) {
                let _ = d.set_visible(h, false);
            }
        }
        note(format!("Ablage aktiv: links {:?}, rechts {:?}", c.parked.left, c.parked.right));
    }
    sync_host(app);
    let app = app.clone();
    std::thread::Builder::new()
        .name("standby-pointer".into())
        .spawn(move || {
            loop {
                std::thread::sleep(Duration::from_millis(TICK_MS));
                tick(&app);
            }
        })
        .ok();
}

/// Ein Takt: Bühne legen, Zeiger auswerten, Ansicht senden.
fn tick(app: &AppHandle) {
    let s = shared(app);
    let d = s.desktop.clone();
    let Some(pointer) = native::cursor() else { return };
    let covers = Covers::of(app);
    let covered = covers.over(pointer);
    let mut dropped = false;
    {
        let mut c = lock(&s.standby);
        c.ticks = c.ticks.wrapping_add(1);
        if c.ticks % SCAN_EVERY == 1 {
            c.scan(d.as_ref());
            // Erst die Größe vom letzten Legen: nach `show_at` ist sie beim nächsten Scan sicher angekommen.
            c.keep_hit_area();
            if native::rect_of(c.stage) != Some(c.work) || !native::is_visible(c.stage) {
                native::show_at(c.stage, c.work);
            }
        }
        if c.drag.is_none() && c.returning.is_none() {
            let h = if covered { standby::hover_away(&c.hover, mono()) } else { standby::hover_step(&c.hover, &c.parked, c.work, c.scale, pointer, mono()) };
            if let Some(p) = h.peek.clone()
                && c.parked.seen.insert(p)
            {
                c.save();
            }
            let preview = (h.show, h.peek.clone()) != (c.hover.show, c.hover.peek.clone());
            c.hover = h;
            if preview {
                crate::standby_peek::sync(&mut c, d.clone());
            }
            if c.hover.near.is_none() {
                c.grip_tick(d.as_ref(), &covers, pointer, native::primary_button_down());
            } else {
                c.no_grip();
            }
        } else {
            c.no_grip();
        }
        let blinks = |slot: &str| standby_view::blinks(&c.parked, &c.info, slot);
        let clicks = c.drag.is_none()
            && !covered
            && (c.grip.is_some() || standby::wants_clicks(&c.hover, &c.parked, c.work, c.scale, pointer, &blinks));
        // Jeden Takt: ändert Tauri die Stilbits (es kennt nur den Startwert), stimmt es gleich wieder.
        native::set_click_through(c.stage, !clicks);
        c.push(app);
        // Wer nicht mehr lebt, fliegt aus der Ablage (alle paar Sekunden geprüft).
        // Nicht gleich nach dem Start: der Host kennt die lebenden Agenten dann noch nicht.
        if c.ticks > 600 && c.ticks % (SCAN_EVERY * 8) == 5 && !c.parked.all().is_empty() {
            dropped = true;
        }
    }
    if dropped {
        crate::standby_rescue::reap(app);
    }
}
