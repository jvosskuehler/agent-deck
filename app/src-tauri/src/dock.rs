//! Andocken und Auto-Hide (`deck/dock/`): Panel bündig an der Kante, eingeklappt nur
//! der Griff. Gerechnet wird in `deck_core::dock`; hier stehen die Fenster und der Takt.
//!
//! Ablauf (docs/IPC.md):
//! - Aufklappen: Panel-Fenster zeigen (noch ganz weggeschnitten), `deck://dock {phase:
//!   open}`, `panel_skin` gleitet es 220 ms herein; der Griff liegt unter dem Panel und
//!   wird erst danach verborgen. So ist die Kante nie einen Moment leer.
//! - Einklappen: `phase: closed`, Griff unter dem Panel zeigen, es gleitet 180 ms hinaus
//!   und gibt ihn frei; frühestens 200 ms später wird es verborgen. Klappt es vorher wieder
//!   auf, gleitet es vom jetzigen Stand zurück.
//! - Ist „Animationen anzeigen“ in Windows aus, steht es sofort am Ziel.
//!
//! Wie in Python liegt das Deck auf dem Hauptmonitor; die Lage entlang der Kante ist
//! `dock_along` aus `deck_settings.json` (sonst mittig). Frei schwebend (`off`) liegt es,
//! wo der Nutzer es hingezogen hat (`panel_pos`), auf dem Monitor dieser Stelle.
//!
//! Größe (`deck/ui/layout.py`): das Fenster folgt dem Inhalt mal Zoom. Der Zoom ist der
//! vom Nutzer an der Ecke gezogene (`panel_zoom`), verkleinert, wenn das Panel sonst
//! nicht auf die Arbeitsfläche passte: lieber alles kleiner als etwas abgeschnitten.
//! Gezeichnet wird er als Zoom der Webview, die Oberfläche misst weiter ihre natürliche
//! Größe.
//!
//! Form, Rand, Schatten und das Gleiten selbst legt `panel_skin`; solange das Panel zu
//! sehen ist, legt nur dieser Thread das Panel-Fenster (Lage und Größe).

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use deck_core::dock::{
    Area, AutoHide, DockAction, Edge, HIDE_AFTER_CLOSE_MS, INSIDE_MARGIN, POLL_MS, Sight, handle_rect, panel_body,
    panel_rect, reveal_zone,
};
use deck_core::panel_skin::OPEN_MS;
use deck_core::zoom::fit_zoom;
use deck_core::view::DockView;
use deck_win::effects::Desktop;
use tauri::{AppHandle, Emitter};

use crate::native;
use crate::panel_skin::{self, Look};
use crate::state::{Shared, lock, shared};
use crate::tooltip;
use crate::ui_windows::{HANDLE, PANEL, get, raw_hwnd};

/// Ersatzgröße des Panels, bis die Oberfläche ihre gemessen hat (CSS-Pixel).
const DEFAULT_CONTENT: (f64, f64) = (900.0, 300.0);
/// Ein Halten fürs Ziehen (`panel_hold`) gilt höchstens so lange: stürzt die Oberfläche
/// mitten im Zug ab, bliebe das Panel sonst für immer offen.
const HOLD_MAX: Duration = Duration::from_secs(60);

pub struct DockCtl {
    pub edge: Edge,
    pub along: Option<i32>,
    auto: AutoHide,
    content: (f64, f64),
    hide_gen: u64,
    t0: Instant,
    panel: isize,
    handle: isize,
    /// Lage des freien Panels (linke obere Ecke, Bildschirmpixel), `panel_pos`.
    pub free: Option<(i32, i32)>,
    /// Vom Nutzer gezogener Zoom (`panel_zoom`).
    pub zoom_user: f64,
    /// Zuletzt an die Webview gegebener, wirksamer Zoom.
    zoom: f64,
    /// Die Oberfläche zieht gerade eine Karte oder einen Block (`panel_hold`).
    drag_hold: Option<Instant>,
    /// Das Panel wird gerade verschoben, gezoomt oder die Kante entlang geschoben
    /// (`panel_drag`).
    pub dragging: bool,
}

/// Wo das Panel liegt und wie groß es gezeichnet wird.
#[derive(Debug, Clone, Copy)]
pub struct Placement {
    pub rect: Area,
    /// Wirksamer Zoom (Webview).
    pub zoom: f64,
    /// Skalierung des Monitors.
    pub scale: f64,
}

/// Arbeitsfläche und Skalierung des Hauptmonitors.
fn primary(desktop: &dyn Desktop) -> (Area, f64) {
    let mons = desktop.monitors();
    match mons.iter().find(|m| m.primary).or(mons.first()) {
        Some(m) => (Area::new(m.work.left, m.work.top, m.work.right, m.work.bottom), m.scale),
        None => (Area::new(0, 0, 1920, 1040), 1.0),
    }
}

impl DockCtl {
    pub fn new(edge: Edge, along: Option<i32>) -> DockCtl {
        DockCtl {
            edge,
            along,
            auto: AutoHide::collapsed(),
            content: DEFAULT_CONTENT,
            hide_gen: 0,
            t0: Instant::now(),
            panel: 0,
            handle: 0,
            free: None,
            zoom_user: 1.0,
            zoom: 1.0,
            drag_hold: None,
            dragging: false,
        }
    }

    fn now_ms(&self) -> f64 {
        self.t0.elapsed().as_secs_f64() * 1000.0
    }

    /// Offen, wenn frei schwebend oder ausgeklappt.
    pub fn open(&self) -> bool {
        self.edge == Edge::Off || self.auto.is_expanded()
    }

    pub fn view(&self) -> DockView {
        DockView {
            edge: self.edge.as_str().into(),
            phase: if self.open() { "open" } else { "closed" }.into(),
            zoom: self.zoom,
        }
    }

    /// Arbeitsfläche, auf der das Panel liegt: angedockt der Hauptmonitor, frei der
    /// Monitor seiner gemerkten Lage.
    fn area(&self, desktop: &dyn Desktop) -> (Area, f64) {
        match (self.edge, self.free) {
            (Edge::Off, Some((x, y))) => monitor_at(desktop, x + 1, y + 1),
            _ => primary(desktop),
        }
    }

    pub fn place(&self, desktop: &dyn Desktop) -> Placement {
        let (work, scale) = self.area(desktop);
        let natural = (self.content.0 * scale, self.content.1 * scale);
        let zoom = fit_zoom(natural, work, self.zoom_user);
        let size = ((natural.0 * zoom).round() as i32, (natural.1 * zoom).round() as i32);
        Placement { rect: panel_rect(self.edge, work, self.along, size, scale, self.free), zoom, scale }
    }

    /// Lage und Aussehen des Panels auf `rect` für `panel_skin`.
    pub fn look(&self, desktop: &dyn Desktop, p: Placement, rect: Area) -> Look {
        let skin = deck_core::panel_skin::Skin {
            size: (rect.width(), rect.height()),
            edge: self.edge,
            k: p.scale * p.zoom,
            light: desktop.light_theme() != Some(false),
        };
        let monitors: Vec<Area> = desktop.monitors().iter().map(|m| Area::new(m.rect.left, m.rect.top, m.rect.right, m.rect.bottom)).collect();
        let motion = deck_core::panel_motion::motion(self.edge, rect, self.area(desktop).0, &monitors);
        Look { rect, skin, motion }
    }

    /// Hält gerade etwas das Panel offen, weil die Oberfläche zieht?
    fn held_by_drag(&self) -> bool {
        self.drag_hold.is_some_and(|t| t.elapsed() < HOLD_MAX)
    }

    pub fn panel_hwnd(&self) -> isize {
        self.panel
    }
}

/// Den wirksamen Zoom an die Webview geben, wenn er sich geändert hat (und die
/// Oberfläche davon wissen lassen).
fn apply_zoom(app: &AppHandle, ctl: &mut DockCtl, zoom: f64) {
    if (zoom - ctl.zoom).abs() < 1e-3 {
        return;
    }
    ctl.zoom = zoom;
    if let Some(w) = get(app, PANEL)
        && let Err(e) = w.set_zoom(zoom)
    {
        crate::applog::note(format!("Zoom {zoom:.2}: {e}"));
    }
    emit(app, ctl);
}

/// Das Panel neu legen: Zoom nachziehen, Fenster an die neue Größe. Sichtbar legt es
/// `panel_skin` samt Form in einem Zug; verborgen bekommt es die Größe beim Zeigen.
pub fn relayout(app: &AppHandle, s: &Shared, ctl: &mut DockCtl) -> Placement {
    let p = ctl.place(s.desktop.as_ref());
    apply_zoom(app, ctl, p.zoom);
    panel_skin::place(ctl.look(s.desktop.as_ref(), p, p.rect));
    p
}

fn emit(app: &AppHandle, ctl: &DockCtl) {
    let _ = app.emit("deck://dock", ctl.view());
}

/// Aufklappen: zeigen, melden, gleiten; den Griff darunter erst danach verbergen.
fn show_open(app: &AppHandle, s: &Shared, ctl: &mut DockCtl) {
    let p = ctl.place(s.desktop.as_ref());
    apply_zoom(app, ctl, p.zoom);
    ctl.hide_gen += 1;
    // Ein sichtbares Panel (Einklappen läuft noch) legt allein panel_skin, sonst sprünge es.
    if !native::is_visible(ctl.panel) {
        panel_skin::conceal(ctl.panel);
        native::show_at(ctl.panel, p.rect);
    }
    panel_skin::place(ctl.look(s.desktop.as_ref(), p, p.rect));
    panel_skin::open(deck_win::glide::animations_enabled());
    emit(app, ctl);
    let (generation, app) = (ctl.hide_gen, app.clone());
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(OPEN_MS as u64 + 40));
        let s = shared(&app);
        let ctl = lock(&s.dock);
        if ctl.hide_gen == generation && ctl.open() {
            native::hide(ctl.handle);
        }
    });
}

/// Einklappen: melden, Griff zeigen, Panel verzögert verbergen.
fn show_closed(app: &AppHandle, s: &Shared, ctl: &mut DockCtl) {
    let (work, scale) = primary(s.desktop.as_ref());
    emit(app, ctl);
    let above = if native::is_visible(ctl.panel) { ctl.panel } else { 0 };
    native::show_below(ctl.handle, handle_rect(ctl.edge, work, ctl.along, scale), above);
    let p = ctl.place(s.desktop.as_ref());
    panel_skin::place(ctl.look(s.desktop.as_ref(), p, p.rect));
    panel_skin::close(deck_win::glide::animations_enabled());
    tooltip::hide(app);
    crate::account_list::close(app);
    ctl.hide_gen += 1;
    let (generation, app) = (ctl.hide_gen, app.clone());
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(HIDE_AFTER_CLOSE_MS));
        let s = shared(&app);
        let ctl = lock(&s.dock);
        if ctl.hide_gen == generation && !ctl.open() {
            native::hide(ctl.panel);
        }
    });
}

/// Beim Start: Fenster merken, gespeicherte Kante anwenden (angedockt sofort zu, ohne
/// Gleiten), Zeiger-Takt starten.
pub fn start(app: &AppHandle) {
    let s = shared(app);
    {
        let mut ctl = lock(&s.dock);
        ctl.panel = raw_hwnd(app, PANEL);
        ctl.handle = raw_hwnd(app, HANDLE);
        panel_skin::start(ctl.panel);
        if ctl.edge == Edge::Off {
            ctl.auto = AutoHide::expanded();
            show_open(app, &s, &mut ctl);
        } else {
            ctl.auto = AutoHide::collapsed();
            show_closed(app, &s, &mut ctl);
        }
    }
    let app = app.clone();
    std::thread::Builder::new()
        .name("dock-pointer".into())
        .spawn(move || {
            loop {
                std::thread::sleep(Duration::from_millis(POLL_MS));
                pointer_tick(&app);
            }
        })
        .ok();
}

/// Ein Takt des Zeiger-Polls.
fn pointer_tick(app: &AppHandle) {
    let s = shared(app);
    let menu = s.menu_open.load(Ordering::SeqCst);
    let (work, scale) = primary(s.desktop.as_ref());
    let mut ctl = lock(&s.dock);
    if !ctl.dragging {
        // Thema oder Skalierung können sich ohne Zutun des Decks ändern.
        let p = ctl.place(s.desktop.as_ref());
        panel_skin::place(ctl.look(s.desktop.as_ref(), p, p.rect));
    }
    if ctl.edge == Edge::Off {
        return;
    }
    // Auch beim Schieben entlang der Kante (`dock_drag`): der Zeiger darf dabei hinaus.
    let hold = menu || ctl.held_by_drag() || ctl.dragging || crate::account_list::is_open(app);
    let p = ctl.place(s.desktop.as_ref());
    let handle = handle_rect(ctl.edge, work, ctl.along, scale);
    // Der Griff wird nur beim Einklappen gelegt, die Zone hier aber jeden Takt vom
    // aktuellen Hauptmonitor gerechnet. Kommt oder geht ein Monitor (KVM), schiebt
    // Windows den Griff irgendwohin, und Hovern über ihm träfe die Zone nicht mehr.
    if !ctl.open() && native::is_visible(ctl.handle) && native::rect_of(ctl.handle).is_some_and(|now| now != handle) {
        native::show_at(ctl.handle, handle);
        crate::applog::note(format!(
            "Griff neu an die Kante gelegt (Monitore geändert): {}×{} bei {},{}",
            handle.width(),
            handle.height(),
            handle.left,
            handle.top
        ));
    }
    let sight = Sight {
        now: ctl.now_ms(),
        pointer: native::cursor(),
        // Der Schattenraum wird mitgezoomt.
        body: panel_body(ctl.edge, p.rect, p.scale * p.zoom),
        zone: reveal_zone(ctl.edge, handle, scale),
        margin: (INSIDE_MARGIN * scale).round() as i32,
        hold,
    };
    match ctl.auto.step(sight) {
        DockAction::Reveal => show_open(app, &s, &mut ctl),
        DockAction::Collapse => show_closed(app, &s, &mut ctl),
        DockAction::None => {}
    }
}

/// Die Oberfläche hat ihre Größe gemessen (CSS-Pixel): Fenster nachziehen.
pub fn content_size(app: &AppHandle, width: f64, height: f64) {
    let s = shared(app);
    let mut ctl = lock(&s.dock);
    ctl.content = (width.max(1.0), height.max(1.0));
    relayout(app, &s, &mut ctl);
}

/// Die Oberfläche beginnt bzw. beendet das Ziehen einer Karte oder eines Blocks: so
/// lange bleibt das Panel offen, auch wenn der Zeiger dabei das Panel verlässt (wie
/// `app._dragging()` im Dock-Poll der Python-Fassung).
pub fn set_hold(app: &AppHandle, hold: bool) {
    let s = shared(app);
    lock(&s.dock).drag_hold = hold.then(Instant::now);
}

/// Kante live wechseln (Einstellungen). Aus dem schwebenden Fenster heraus bleibt das
/// Panel offen, bis der Zeiger es verlässt; ein Wechsel zwischen Kanten behält den
/// Zustand (offen bleibt offen, zu bleibt zu).
pub fn set_edge(app: &AppHandle, edge: Edge) {
    let s = shared(app);
    let mut ctl = lock(&s.dock);
    if ctl.edge == edge {
        return;
    }
    let was_off = ctl.edge == Edge::Off;
    let expanded = ctl.auto.is_expanded();
    ctl.edge = edge;
    if edge == Edge::Off || was_off || expanded {
        ctl.auto = AutoHide::expanded();
        show_open(app, &s, &mut ctl);
    } else {
        ctl.auto = AutoHide::collapsed();
        show_closed(app, &s, &mut ctl);
    }
}

/// Ein zweiter Programmstart will das Deck sehen: aufklappen und eine Weile offen
/// halten (der Zeiger steht ja nicht darauf). Schwebend genügt nach vorn holen.
pub fn reveal_for_request(app: &AppHandle) {
    let s = shared(app);
    let mut ctl = lock(&s.dock);
    let now = ctl.now_ms();
    if ctl.edge == Edge::Off || ctl.auto.reveal_for_request(now) == DockAction::Reveal {
        show_open(app, &s, &mut ctl);
    }
}

/// Monitor der Karte für den Tooltip: Arbeitsfläche und Skalierung des Monitors, der
/// den Punkt enthält (sonst der Hauptmonitor).
pub fn monitor_at(desktop: &dyn Desktop, x: i32, y: i32) -> (Area, f64) {
    let mons = desktop.monitors();
    match mons.iter().find(|m| m.rect.contains(x, y)) {
        Some(m) => (Area::new(m.work.left, m.work.top, m.work.right, m.work.bottom), m.scale),
        None => primary(desktop),
    }
}

/// Liegt das Panel gerade offen? (Tooltips nur dann.)
pub fn is_open(app: &AppHandle) -> bool {
    lock(&shared(app).dock).open()
}
