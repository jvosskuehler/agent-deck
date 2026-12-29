//! Windows Terminal als Host der Agenten (`deck/ops/wt_host.py`). Jede Frage und jedes
//! Kommando des Decks landet hier:
//!
//! | Frage / Kommando | Windows Terminal |
//! |---|---|
//! | welche Slots leben | `.wtpid`-Dateien mit lebender Shell |
//! | [`WtHost::create_agent`] | `wt.exe -w deck-<Slot> new-tab` an seinem Platz im Raster, danach kacheln |
//! | [`WtHost::focus_pane`] | Fenster mit dem Slot als Titel nach vorn |
//! | [`WtHost::send_text`] / [`WtHost::key`] | Eingabepuffer der Konsole (über `deck-console`) |
//! | [`WtHost::close_agent`] | Prozessbaum der Pane-Shell beenden, Fenster gleich verstecken, auch mehrere unter einem Vorhang (`wt_close.rs`) |
//! | [`WtHost::restart_agent`] | Agent im selben Slot unter einem anderen Konto neu öffnen (`wt_restart.rs`) |
//! | Reserve-Agent (nur auf Wunsch einer Erweiterung) | versteckt vorgewärmtes Fenster, das [`WtHost::create_agent`] übernimmt (`wt_reserve.rs`) |
//! | gesehen | Vordergrundfenster trägt den Slot-Titel |
//!
//! Welche Buchstaben in Windows Terminal leben, steht in `wt_hosts.json`
//! (`{Buchstabe: Ordner}`). Ein WT-Block gilt als verbunden, solange er dort steht: das
//! Deck kann sein Fenster jederzeit selbst öffnen. Alles, was Fenster oder Prozesse
//! anfasst, läuft hintereinander auf EINEM Arbeiter-Thread ([`Worker`]); ein Klick soll
//! den Takt nicht anhalten.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use deck_core::crash_resume::Ended;
use deck_core::paths::{load_json, save_json};
use deck_core::restore::Env;
use deck_core::wt::{self, Step};
use deck_core::wt_spec::LaunchAccount;
use deck_win::Rect;
use deck_win::effects::Desktop;
use deck_win::console_input::Step as ConsoleStep;
use serde_json::Value;

use crate::applog::note;
use crate::worker::Worker;
use crate::wt_setup::{WtEffects, WtSetup};
use crate::wt_tiles::{self, WtTiler};

#[path = "wt_alive.rs"]
mod alive;
#[path = "wt_curtain.rs"]
mod curtain;
use curtain::*;
#[path = "wt_front.rs"]
mod front;
#[path = "wt_grid.rs"]
mod grid;
use grid::SETTLE_AFTER_S;
#[path = "wt_screens.rs"]
mod screens;
#[path = "wt_start.rs"]
mod start;
use start::OPEN_WAIT;
#[path = "wt_reserve.rs"]
mod reserve;
pub use reserve::ReserveState;
#[path = "wt_restart.rs"]
mod restart;
pub use restart::Restart;
#[path = "wt_env.rs"]
mod env;
#[path = "wt_reopen.rs"]
mod reopen;
#[path = "wt_open.rs"]
mod open;
use open::{OpenQueue, OpenRequest, ParkedNow};
#[path = "wt_close.rs"]
mod close;
use close::{CloseQueue, CloseRequest};

/// Hier merkt sich das Deck die vermessene Zeichenzelle der Agentenfenster (neben
/// `wt_hosts.json`), damit auch das erste Fenster nach einem Neustart passt.
const CELL_FILE: &str = "wt_cell.json";

/// Die Buchstaben, die in Windows Terminal leben, geteilt mit dem Rahmen-Thread.
pub type HostMap = Arc<RwLock<BTreeMap<String, String>>>;

/// Gesetzt, solange das Deck mehrere Agentenfenster hintereinander anfasst (alle holen,
/// alle verstecken, Block nach vorn). Ringe und Schatten warten so lange: sonst würden sie
/// für jeden Zwischenstand neu gemalt.
pub type FrameHold = Arc<AtomicBool>;

pub struct WtHost {
    setup: WtSetup,
    fx: WtEffects,
    worker: Worker,
    hosts: HostMap,
    pending: HashMap<String, f64>,
    alive: BTreeMap<String, u32>,
    /// Startzeit der Shell je lebendem Slot, Unix-Sekunden.
    started: BTreeMap<String, f64>,
    /// PID und Startzeit (FILETIME) der Shell je lebendem Slot, wie in `.wtpid`.
    shells: BTreeMap<String, (u32, i64)>,
    alive_ts: f64,
    last_fg: Option<String>,
    tiler: WtTiler,
    /// Zuletzt gemessene Fensterlage je Block (Zeitpunkt, Reihen, Spalten des Monitors).
    screen: HashMap<String, (f64, Vec<Vec<String>>, u32)>,
    frame_hold: FrameHold,
    /// Angeforderte Fenster, die mit Vorgabe aufgehen: daran wird die Zelle vermessen.
    spots: HashMap<String, wt::Spot>,
    /// Zeichenzelle der Agentenfenster, Pixel bei 100 % ([`wt::learn_cell`]).
    cell: (f64, f64),
    clock: fn() -> f64,
    /// Slots, die das Deck gerade selbst schließt: ihr Tod ist kein Ereignis.
    closing: BTreeSet<String>,
    /// Der Zustandsordner war beim letzten Blick nicht lesbar: „niemand lebt“ heißt dann nichts.
    unreadable: bool,
    /// Eben geöffnete Anmeldefenster (Titel, suchen bis), die noch nach vorn müssen.
    login_fronts: Vec<(String, f64)>,
    /// Pane-Shells, die seit dem letzten [`Self::drain_ended`] gestorben sind.
    ended: Vec<Ended>,
    /// Schon einmal nachgesehen? Was beim allerersten Blick tot ist, starb vor diesem Deck.
    scanned: bool,
    /// Fällige Nachlege-Durchgänge je Block ([`SETTLE_AFTER_S`]).
    settle: Vec<(String, f64)>,
    /// Farbschema neuer Agentenfenster bei festem Hell/Dunkel (`--colorScheme`); `None` =
    /// das Profil wählt nach dem Thema von Windows Terminal.
    scheme: Option<&'static str>,
    /// Lage der Fenster je Monitorsatz (`wt_screens.rs`).
    memory: deck_core::screen_memory::ScreenMemory,
    /// Der versteckt wartende Reserve-Agent (`wt_reserve.rs`). Er zählt nirgends als
    /// lebender Slot, bis [`Self::create_agent`] ihn übernimmt.
    reserve: ReserveState,
    /// Slots in der Standby-Ablage (`crate::standby`): sie leben, werden aber nicht
    /// gekachelt, auch wenn ihr Fenster kurz zu sehen ist (Vorschau, Ziehen).
    parked: BTreeSet<String>,
    /// Gewünschte Reihenfolge fürs nächste Kacheln eines Blocks ([`Self::retile_as`]).
    next_order: HashMap<String, Vec<String>>,
    /// Agenten, deren Fenster das Deck gerade selbst neu öffnet (`wt_restart.rs`).
    restarts: restart::Restarts,
    /// Mitten im Neustart geschlossene Agenten, deren neue Shell noch kommen kann: bis wann.
    dropped_restarts: BTreeMap<String, f64>,
    /// Vom früheren Deck begonnene Neustarts, deren alte Shell noch lebt (`wt_restart.rs`).
    undone_restarts: Vec<(String, String)>,
    /// Angeforderte Starts für den Arbeiter-Thread (`wt_open.rs`).
    opens: OpenQueue,
    /// Angeforderte Schließen für den Arbeiter-Thread (`wt_close.rs`).
    closes: CloseQueue,
    /// Beendet die Shells geschlossener Agenten, ohne den Arbeiter-Thread aufzuhalten.
    ender: Arc<Worker>,
    /// [`Self::parked`] für Aufträge, die erst beim Laufen entscheiden, wen sie kacheln.
    parked_now: ParkedNow,
    /// Namen, die gleich wiederkommen (Fortsetzen, Wiederherstellen): vom Deck je Takt gesetzt.
    held: BTreeSet<String>,
    /// In welcher Umgebung jeder Agent läuft (`wt_env.rs`).
    envs: env::SlotEnvs,
    /// Während eines Wiederherstellens: der Slot, unter dem der Chat vorher lief.
    reattach: Option<String>,
}

/// Eingabe-Schritte aus dem Fachkern in die Form von `deck-console` (Pausen als Dauer).
fn to_console(steps: Vec<Step>) -> Vec<ConsoleStep> {
    steps
        .into_iter()
        .map(|s| match s {
            Step::Text(t) => ConsoleStep::Text(t),
            Step::Sleep(sec) => ConsoleStep::Sleep(std::time::Duration::from_secs_f64(sec.max(0.0))),
        })
        .collect()
}

impl WtHost {
    pub fn new(setup: WtSetup, fx: WtEffects, worker: Worker, clock: fn() -> f64) -> WtHost {
        let hosts: BTreeMap<String, String> = match load_json(&setup.hosts_file) {
            Some(Value::Object(m)) => m.into_iter().filter_map(|(k, v)| v.as_str().map(|s| (k, s.to_string()))).collect(),
            _ => BTreeMap::new(),
        };
        let num = |v: &Value, k: &str| v.get(k).and_then(Value::as_f64).filter(|n| n.is_finite() && *n >= 1.0);
        let cell = load_json(&setup.hosts_file.with_file_name(CELL_FILE))
            .and_then(|v| Some((num(&v, "w")?, num(&v, "h")?)))
            .filter(|c| wt::plausible_cell(*c))
            .unwrap_or(wt::CELL_DIP_DEFAULT);
        let reserve = ReserveState::load(&setup.hosts_file);
        let envs = env::SlotEnvs::load(&setup.hosts_file);
        let memory = screens::load(&setup);
        let ender = Arc::new(worker.beside("wt-close"));
        WtHost {
            setup,
            fx,
            worker,
            hosts: Arc::new(RwLock::new(hosts)),
            pending: HashMap::new(),
            alive: BTreeMap::new(),
            started: BTreeMap::new(),
            shells: BTreeMap::new(),
            alive_ts: -1.0,
            last_fg: None,
            tiler: WtTiler::default(),
            screen: HashMap::new(),
            frame_hold: FrameHold::default(),
            spots: HashMap::new(),
            cell,
            clock,
            closing: BTreeSet::new(),
            unreadable: false,
            login_fronts: Vec::new(),
            ended: Vec::new(),
            scanned: false,
            settle: Vec::new(),
            scheme: None,
            memory,
            reserve,
            parked: BTreeSet::new(),
            next_order: HashMap::new(),
            dropped_restarts: BTreeMap::new(),
            undone_restarts: Vec::new(),
            restarts: restart::Restarts::default(),
            opens: OpenQueue::default(),
            closes: CloseQueue::default(),
            ender,
            parked_now: ParkedNow::default(),
            held: BTreeSet::new(),
            envs,
            reattach: None,
        }
    }

    /// Farbschema für neue Agentenfenster (`deck_core::appearance::Appearance::wt_scheme`).
    /// Offene Fenster behalten ihres bis zum nächsten Start: Windows Terminal kann das
    /// Schema eines laufenden Fensters von außen nicht umstellen.
    pub fn set_color_scheme(&mut self, scheme: Option<&'static str>) {
        self.scheme = scheme;
    }

    /// Wer in der Standby-Ablage liegt. Der nächste Blick kachelt ohne sie.
    pub fn set_parked(&mut self, parked: BTreeSet<String>) {
        if self.parked != parked {
            if let Ok(mut p) = self.parked_now.write() {
                *p = parked.iter().cloned().collect();
            }
            self.parked = parked;
            self.alive_ts = -1.0;
        }
    }

    pub fn host_map(&self) -> HostMap {
        self.hosts.clone()
    }

    pub fn frame_hold(&self) -> FrameHold {
        self.frame_hold.clone()
    }

    fn hosts(&self) -> BTreeMap<String, String> {
        self.hosts.read().map(|h| h.clone()).unwrap_or_default()
    }

    fn save(&self) {
        let m: serde_json::Map<String, Value> = self.hosts().into_iter().map(|(k, v)| (k, Value::from(v))).collect();
        let _ = save_json(&self.setup.hosts_file, &Value::Object(m));
    }

    pub fn has(&self, win: &str) -> bool {
        self.hosts.read().is_ok_and(|h| h.contains_key(win))
    }

    /// Ordner eines WT-Blocks.
    pub fn folder(&self, win: &str) -> Option<String> {
        self.hosts.read().ok().and_then(|h| h.get(win).cloned())
    }

    /// `(Buchstabe, Ordner)` aller WT-Blöcke.
    pub fn blocks(&self) -> Vec<(String, String)> {
        self.hosts().into_iter().collect()
    }

    /// Fenstertitel → Slot, wenn das Fenster ein Agent eines WT-Blocks ist.
    pub fn slot_of_title(hosts: &HostMap, title: &str) -> Option<String> {
        let slot = wt::slot_from_title(Some(title))?;
        let letter: String = slot.chars().take(1).collect();
        hosts.read().ok().filter(|h| h.contains_key(&letter)).map(|_| slot)
    }

    /// Den Block vergessen. Laufende Panes bleiben offen: „vergessen“ heißt, das Deck
    /// schaut nicht mehr hin, es schließt nichts.
    pub fn forget(&mut self, win: &str) -> bool {
        let gone = self.hosts.write().map(|mut h| h.remove(win).is_some()).unwrap_or(false);
        if gone {
            self.save();
        }
        gone
    }

    /// Einen Buchstaben als Windows-Terminal-Block für diesen Ordner anlegen.
    pub fn open_repo(&mut self, win: &str, folder: &str) {
        if let Ok(mut h) = self.hosts.write() {
            h.insert(win.to_string(), folder.to_string());
        }
        self.save();
    }

    /// Text an den Agenten. `submit`: Text schreiben und per EIGENEM Enter abschicken
    /// (ein langer Prompt kommt als Paste an, ein mitgeschicktes Enter würde
    /// verschluckt); sonst wird die Zeile direkt ausgeführt (Slash-Kommandos).
    /// `false` = der Slot lebt nicht.
    pub fn send_text(&mut self, slot: &str, text: &str, submit: bool) -> bool {
        self.input(slot, wt::send_steps(text, !submit, submit))
    }

    /// Eine Taste (`enter`, `esc`, `shift-tab` …), `repeat`-mal.
    pub fn wt_exe(&self) -> &str {
        &self.setup.wt_exe
    }

    pub fn key(&mut self, slot: &str, key: &str, repeat: u32) -> bool {
        self.input(slot, wt::key_steps(key, repeat))
    }

    fn input(&mut self, slot: &str, steps: Vec<Step>) -> bool {
        let Some(pid) = self.alive_slots().get(slot).copied() else { return false };
        let (c, steps) = (self.fx.console.clone(), to_console(steps));
        self.worker.run(move || {
            if let Err(e) = c.send(pid, &steps) {
                note(format!("wt_host.input pid={pid}: {e}"));
            }
        });
        true
    }

    /// Den Agenten beenden: die Shell des Panes samt claude (Profil „Agent Deck“ macht
    /// das Fenster dann selbst zu), auch mitten im Neustart. `false` = der Slot lebt nicht.
    pub fn close_agent(&mut self, slot: &str) -> bool {
        if self.drop_restart(slot) {
            return true;
        }
        let Some(pid) = self.alive_slots().get(slot).copied() else { return false };
        note(format!("Agent {slot}: wird geschlossen (pid {pid})"));
        let pid_file = self.setup.state_dir.join(format!("{slot}{}", wt::PID_SUFFIX));
        self.closing.insert(slot.to_string());
        // Die übrigen des Blocks in ihrer jetzigen Reihenfolge: sie rücken unter dem
        // Vorhang zusammen, man sieht weder das Loch noch das Nachrutschen.
        let win: String = slot.chars().take(1).collect();
        let lying: Vec<String> = self.screen_rows(&win).0.concat();
        let rest = deck_core::arrange::keep_order(&lying, &self.terminals(&win), Some(slot));
        self.screen.remove(&win);
        if let Ok(mut q) = self.closes.lock() {
            q.push_back(CloseRequest { slot: slot.to_string(), win, pid, pid_file, rest });
        }
        let (d, procs, hold, queue, parked, ender) =
            (self.fx.desktop.clone(), self.fx.procs.clone(), self.frame_hold.clone(), self.closes.clone(), self.parked_now.clone(), self.ender.clone());
        self.worker.run(move || {
            let ending = close::close_queued(d.as_ref(), &queue, &hold, &parked);
            if ending.is_empty() {
                return;
            }
            ender.run(move || close::end_shells(d.as_ref(), procs.as_ref(), ending));
        });
        self.alive_ts = -1.0;
        true
    }
}

/// Für Tests, die einen Neustart des Decks nachstellen: derselbe Host noch einmal frisch.
#[cfg(test)]
impl WtHost {
    pub(crate) fn setup_for_tests(&self) -> WtSetup {
        self.setup.clone()
    }
    pub(crate) fn effects_for_tests(&self) -> WtEffects {
        self.fx.clone()
    }
}
