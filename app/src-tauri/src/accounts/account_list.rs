//! Die Kontenliste der Leiste als eigenes Fenster (`accounts`, docs/IPC.md): sie klappt
//! unter dem Panel auf, wo im Panel-Fenster kein Platz ist. Gerechnet wird in
//! `deck_core::account_list` (Lage) und `account_list_watch` (wann sie von selbst zugeht).
//!
//! Ablauf: Klick auf den Kontoknopf → `account_list_toggle` mit den Ankern. Die Ansicht
//! misst sich und meldet `account_list_size`; die Antwort sagt ihr, wie sie die Bühne
//! füllt (Liste oben oder unten, Einzelheiten rechts oder links). Hat sie das gezeichnet,
//! meldet sie `account_list_ready`: erst dann wird das Fenster gelegt und gezeigt, und
//! `deck://overlay-shown` lässt sie einblenden. Beim Schließen blendet sie aus, das
//! Fenster verschwindet danach (wie beim Tooltip).
//!
//! **Die Liste nimmt den Tastaturfokus**, anders als Panel, Griff und Tooltip. Sie geht
//! nur nach einem Klick auf, nie durch bloßes Zeigen, und mit dem Fokus sagt Windows
//! selbst, wann woandershin geklickt wurde (`Focused(false)`); Escape und die Pfeiltasten
//! kommen an. Beim Schließen bekommt das Fenster den Fokus zurück, das ihn vorher hatte,
//! außer der Nutzer hat ihn inzwischen selbst einem fremden Fenster gegeben.
//!
//! Solange die Liste offen ist, klappt das Panel nicht ein (`dock::pointer_tick` fragt
//! [`is_open`]).

use std::sync::Mutex;
use std::time::{Duration, Instant};

use deck_core::account_list::{AccountListLayout, Anchors, Placed, Sizes, place};
use deck_core::account_list_watch::{Glance, Watch, WatchAction, gives_focus_back};
use deck_core::dock::POLL_MS;
use deck_core::panel_motion::{FADE_OUT_MS, FADE_SLACK_MS};
use deck_win::Hwnd;
use tauri::{AppHandle, Emitter, Manager, WindowEvent};

use crate::native;
use crate::state::{lock, shared};
use crate::ui_windows::{PANEL, companion, get, raw_hwnd};

pub const ACCOUNTS: &str = "accounts";
const EVENT: &str = "deck://account-list";
/// Nach einem Fokusverlust so lange warten, bevor gefragt wird, wer jetzt vorn ist: der
/// Wechsel in die Webview des eigenen Fensters meldet sich auch als Verlust.
const BLUR_SETTLE: Duration = Duration::from_millis(40);

struct Session {
    /// Unterscheidet diese offene Liste von der nächsten (für den Wächter-Thread).
    id: u64,
    anchors: Anchors,
    /// Zoom des Panels beim Öffnen: die Liste ist so groß gezeichnet wie das Panel.
    zoom: f64,
    /// Das Fenster, das den Fokus hatte, bevor die Liste aufging.
    back: Option<Hwnd>,
    placed: Option<Placed>,
    shown: bool,
}

#[derive(Default)]
pub struct ListState {
    session: Option<Session>,
    next_id: u64,
}

type Cell = Mutex<ListState>;

/// Fenster anlegen (unsichtbar). Wie ein Begleiter, aber immer oben und mit Fokus.
pub fn create(app: &AppHandle) -> tauri::Result<()> {
    app.manage(Cell::default());
    let w = companion(app, ACCOUNTS, "Agent Deck Konten", (420.0, 260.0))?;
    w.set_always_on_top(true)?;
    w.set_focusable(true)?;
    let handle = app.clone();
    w.on_window_event(move |e| {
        if let WindowEvent::Focused(false) = e {
            // Läuft auf dem Hauptthread: der darf nicht auf eine Sperre warten.
            let app = handle.clone();
            std::thread::spawn(move || focus_lost(&app));
        }
    });
    Ok(())
}

fn with<T>(app: &AppHandle, f: impl FnOnce(&mut ListState) -> T) -> Option<T> {
    app.try_state::<Cell>().map(|cell| f(&mut lock(&cell)))
}

/// Hält die Liste das Panel gerade offen?
pub fn is_open(app: &AppHandle) -> bool {
    with(app, |st| st.session.is_some()).unwrap_or(false)
}

fn foreground(app: &AppHandle) -> Option<Hwnd> {
    shared(app).desktop.foreground().map(|w| w.hwnd)
}

/// Klick auf den Kontoknopf: auf, beim zweiten Klick wieder zu.
pub fn toggle(app: &AppHandle, anchors: Anchors) {
    if is_open(app) {
        close(app);
        return;
    }
    if !crate::dock::is_open(app) {
        return;
    }
    let zoom = lock(&shared(app).dock).view().zoom;
    if let Some(w) = get(app, ACCOUNTS)
        && let Err(e) = w.set_zoom(zoom)
    {
        crate::applog::note(format!("Kontenliste: Zoom {zoom:.2}: {e}"));
    }
    let back = foreground(app);
    crate::tooltip::hide(app);
    with(app, |st| {
        st.next_id += 1;
        st.session = Some(Session { id: st.next_id, anchors, zoom, back, placed: None, shown: false });
    });
    let _ = app.emit(EVENT, true);
}

/// Die Ansicht hat sich gemessen: Lage rechnen und sagen, wie die Bühne zu füllen ist.
/// Steht die Liste schon (ein Fehlersatz kam dazu), zieht das Fenster gleich nach.
pub fn content_size(app: &AppHandle, sizes: Sizes) -> AccountListLayout {
    let s = shared(app);
    let Some(Some((anchors, zoom))) = with(app, |st| st.session.as_ref().map(|x| (x.anchors, x.zoom))) else {
        return AccountListLayout::default();
    };
    let b = anchors.button;
    let (work, scale) = crate::dock::monitor_at(s.desktop.as_ref(), b.x + b.width / 2, b.y + b.height / 2);
    let placed = place(anchors, sizes, work, scale * zoom);
    let shown = with(app, |st| {
        st.session.as_mut().is_some_and(|x| {
            x.placed = Some(placed);
            x.shown
        })
    });
    if shown == Some(true) {
        native::move_to(raw_hwnd(app, ACCOUNTS), placed.window);
    }
    placed.layout
}

/// Die Ansicht hat die Bühne gezeichnet: zeigen, Fokus geben, Wächter starten.
pub fn ready(app: &AppHandle) {
    let start = with(app, |st| {
        let x = st.session.as_mut().filter(|x| !x.shown)?;
        let placed = x.placed?;
        x.shown = true;
        Some((x.id, placed))
    });
    let Some(Some((id, placed))) = start else { return };
    let me = raw_hwnd(app, ACCOUNTS);
    native::show_at(me, placed.window);
    let _ = app.emit("deck://overlay-shown", ACCOUNTS);
    // Nicht `set_focus` von Tauri: das tut nichts, solange Tauri das Fenster für
    // unsichtbar hält (gezeigt wird es an ihm vorbei). Die Webview holt sich die Tasten
    // selbst, sobald ihr Fenster den Fokus hat.
    if !matches!(shared(app).desktop.focus(Hwnd(me)), Ok(true)) {
        crate::applog::note("Kontenliste: bekam den Fokus nicht; sie schließt dann über Zeiger und Klick");
    }
    let app = app.clone();
    std::thread::Builder::new().name("account-list".into()).spawn(move || watch(&app, id)).ok();
}

/// Solange diese Liste offen ist: zu, wenn der Zeiger endgültig weg ist oder woanders
/// gedrückt wird.
fn watch(app: &AppHandle, id: u64) {
    let t0 = Instant::now();
    let mut watch = Watch::default();
    loop {
        std::thread::sleep(Duration::from_millis(POLL_MS));
        let Some(Some(list)) = with(app, |st| st.session.as_ref().filter(|x| x.id == id).and_then(|x| x.placed).map(|p| p.window)) else {
            return;
        };
        let panel = raw_hwnd(app, PANEL);
        let glance = Glance {
            now: t0.elapsed().as_secs_f64() * 1000.0,
            pointer: native::cursor(),
            panel: native::is_visible(panel).then(|| native::rect_of(panel)).flatten(),
            list,
            pressed: native::primary_button_down(),
        };
        if watch.step(glance) == WatchAction::Close {
            // Ein Druck woandershin meint das Fenster dort: der Fokus bleibt, wo er hinfällt.
            // Sonst holte ihn das Schließen zurück, bevor Windows das neue Fenster aktiviert hat.
            finish(app, !glance.pressed);
            return;
        }
    }
}

/// Das Fenster der Liste hat den Fokus verloren: zu, wenn wirklich ein anderes vorn ist.
fn focus_lost(app: &AppHandle) {
    std::thread::sleep(BLUR_SETTLE);
    let me = raw_hwnd(app, ACCOUNTS);
    if foreground(app).is_some_and(|h| h.raw() == me) {
        return;
    }
    close(app);
}

/// Liste schließen. Liegt der Fokus noch beim Deck, geht er an das Fenster von vorher zurück.
pub fn close(app: &AppHandle) {
    finish(app, true);
}

fn finish(app: &AppHandle, focus_back: bool) {
    let Some(Some(session)) = with(app, |st| st.session.take()) else { return };
    let me = raw_hwnd(app, ACCOUNTS);
    let front = shared(app).desktop.foreground().map(|w| w.pid);
    if session.shown
        && focus_back
        && gives_focus_back(front, std::process::id())
        && let Some(back) = session.back.filter(|h| h.raw() != me)
    {
        // Ein Fenster, das es nicht mehr gibt, scheitert still: dann bleibt der Fokus,
        // wo Windows ihn nach dem Verbergen hinlegt.
        let _ = shared(app).desktop.focus(back);
    }
    let _ = app.emit(EVENT, false);
    if !session.shown {
        native::hide(me);
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(FADE_OUT_MS + FADE_SLACK_MS));
        if with(&app, |st| st.session.is_none() && st.next_id == session.id) == Some(true) {
            native::hide(raw_hwnd(&app, ACCOUNTS));
        }
    });
}

#[tauri::command]
pub async fn account_list_toggle(app: AppHandle, anchors: Anchors) -> Result<(), String> {
    toggle(&app, anchors);
    Ok(())
}

#[tauri::command]
pub async fn account_list_size(app: AppHandle, sizes: Sizes) -> Result<AccountListLayout, String> {
    Ok(content_size(&app, sizes))
}

#[tauri::command]
pub async fn account_list_ready(app: AppHandle) -> Result<(), String> {
    ready(&app);
    Ok(())
}

#[tauri::command]
pub async fn account_list_close(app: AppHandle) -> Result<(), String> {
    close(&app);
    Ok(())
}
