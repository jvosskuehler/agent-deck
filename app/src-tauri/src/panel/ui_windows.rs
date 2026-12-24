//! Die Fenster der Oberfläche (docs/IPC.md). Alle laden dieselbe Seite und wählen ihre
//! Ansicht über den Hash.
//!
//! | Label | Eigenschaften |
//! |---|---|
//! | `panel` | rahmenlos, deckend und auf seine Form zugeschnitten (`panel_skin`), immer oben, nicht in der Taskleiste, nie aktiv beim Zeigen |
//! | `handle` | dasselbe, klein, nie aktiv |
//! | `tooltip` | dasselbe, klickt durch |
//! | `standby` | dasselbe über der ganzen Arbeitsfläche des Agentenmonitors, klickt durch außer auf Marken, Karte und Griff |
//! | `accounts` | Kontenliste der Leiste, nimmt als einzige Überlagerung den Fokus (`account_list.rs`) |
//! | `settings` | normales Fenster, Titelleiste folgt dem Thema (Windows oder „Hell/Dunkel“), Schließen versteckt nur |
//! | `ticket` | kleiner Dialog „Ticket zuweisen“, Schließen versteckt nur |
//! | `keys` | „Tastenkürzel“, nur zum Ansehen, Schließen versteckt nur |
//! | `costs` | Tokenkosten je Ticket in der freien Kachel neben den Agenten bzw. per Taste aufgeklappt (`cost_window.rs`), Begleiter wie [`companion`] |
//! | `dictation` | Anzeige beim Diktieren über dem Eingabefeld (`dictation_window.rs`), klickt durch, ebenfalls ein Begleiter |
//!
//! Jeder Dialog (`dialog()`) ist so hoch wie sein Inhalt: die Ansicht misst sich mit
//! `useDialogFit`, Rust setzt die Höhe (`fit_dialog`). Ein Rollbalken erscheint nur, wenn
//! der Inhalt höher als der Bildschirm ist. Wer einen Dialog dazubaut, hängt ihn dort an.
//!
//! Erweiterungen (`extension.rs`) legen ihre Fenster in `setup` mit [`companion`] an:
//! dieselbe Seite, eigener Hash.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent};

pub const PANEL: &str = "panel";
pub const HANDLE: &str = "handle";
pub const TOOLTIP: &str = "tooltip";
pub const SETTINGS: &str = "settings";
pub const TICKET: &str = "ticket";
pub const KEYS: &str = "keys";
pub const STANDBY: &str = "standby";
pub const COSTS: &str = "costs";
pub const DICTATION: &str = "dictation";

/// Alle Fenster des Decks teilen sich einen Renderer: es sind lauter kleine Seiten derselben
/// App, und je Fenster ein eigener Prozess kostete um 25 bis 50 MB. Die drei
/// abgeschalteten Merkmale sind die Vorgabe von wry, die eigene Argumente ersetzen.
const BROWSER_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --process-per-site";

/// Grundgerüst jedes Fensters. Nur im Messstand (`tools/probe`) gesetzt:
/// `AGENT_DECK_DEVTOOLS_PORT` öffnet den DevTools-Port der WebView2, darüber ruft das
/// Messskript dieselben Befehle wie ein Klick. Die Umgebungsvariable und die Richtlinie
/// der WebView2 für Zusatzargumente greifen nicht, weil Tauri eigene setzt; die Argumente
/// müssen in allen Fenstern gleich sein, sonst lehnt WebView2 das zweite ab.
fn builder<'a>(app: &'a AppHandle, label: &str) -> WebviewWindowBuilder<'a, tauri::Wry, AppHandle> {
    let b = WebviewWindowBuilder::new(app, label, WebviewUrl::App(format!("index.html#/{label}").into()));
    match std::env::var("AGENT_DECK_DEVTOOLS_PORT").ok().and_then(|p| p.parse::<u16>().ok()) {
        Some(port) => b.additional_browser_args(&format!("{BROWSER_ARGS} --remote-debugging-port={port}")),
        None => b.additional_browser_args(BROWSER_ARGS),
    }
}

/// Rahmenlose Überlagerung (Panel, Griff, Tooltip): versteckt angelegt, gezeigt wird
/// sie über `native::show_at`.
fn overlay(app: &AppHandle, label: &str, title: &str, size: (f64, f64)) -> tauri::Result<WebviewWindow> {
    let base = builder(app, label).title(title).inner_size(size.0, size.1).decorations(false);
    // Das Panel ist deckend: eine durchsichtige WebView2 glättet Schrift nur in
    // Graustufen. Seine Form bekommt es als Fensterausschnitt (`panel_skin`).
    let base = if label == PANEL { base.transparent(false).background_color(panel_ground()) } else { base.transparent(true) };
    base.shadow(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .resizable(false)
        // Nicht minimierbar: Win+M nähme sonst den Griff mit, und nichts holt ihn zurück.
        .minimizable(false)
        .maximizable(false)
        .focusable(false)
        .focused(false)
        .visible(false)
        // Kein eigenes Thema je Fenster: es gilt das der App, also Windows oder die feste
        // Wahl unter „Hell/Dunkel“ (`crate::appearance`).
        .theme(None)
        .build()
}

fn panel_ground() -> tauri::window::Color {
    let (r, g, b) = deck_core::panel_skin::panel_rgb(deck_win::theme::forced().or_else(deck_win::focus::apps_use_light_theme) != Some(false));
    tauri::window::Color(r, g, b, 255)
}

/// Ein Begleiter der Agentenfenster für Erweiterungen: rahmenlos, nicht in der
/// Taskleiste, nie aktiv, aber **nicht** immer oben. Er gehört zu den Agenten und geht mit
/// ihnen nach hinten; wo er liegt, bestimmt die Erweiterung (`native::show_behind`,
/// `native::show_above`). Versteckt angelegt, Seite `index.html#/<label>`.
pub fn companion(app: &AppHandle, label: &str, title: &str, size: (f64, f64)) -> tauri::Result<WebviewWindow> {
    builder(app, label)
        .title(title)
        .inner_size(size.0, size.1)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .always_on_top(false)
        .skip_taskbar(true)
        .resizable(false)
        .minimizable(false)
        .maximizable(false)
        .focusable(false)
        .focused(false)
        .visible(false)
        .theme(None)
        .build()
}

/// Normales Fenster, das beim Schließen nur verschwindet (der nächste Aufruf zeigt es
/// sofort wieder, ohne die Seite neu zu laden).
fn dialog(app: &AppHandle, label: &str, title: &str, size: (f64, f64)) -> tauri::Result<WebviewWindow> {
    let w = builder(app, label)
        .title(title)
        .inner_size(size.0, size.1)
        .resizable(false)
        .maximizable(false)
        .minimizable(false)
        .always_on_top(true)
        .visible(false)
        // Kein eigenes Thema je Fenster: es gilt das der App, also Windows oder die feste
        // Wahl unter „Hell/Dunkel“ (`crate::appearance`).
        .theme(None)
        .build()?;
    let me = w.clone();
    w.on_window_event(move |e| match e {
        WindowEvent::CloseRequested { api, .. } => {
            api.prevent_close();
            let _ = me.hide();
        }
        // Vom Nutzer gezogen: neuer Anker; selbst gesetzt: ignoriert (`dialog_fit`).
        WindowEvent::Moved(p) => crate::dialog_fit::moved(me.label(), p.x, p.y),
        // Windows hat das Fenster beim Monitorwechsel mitskaliert: Größe neu anlegen.
        WindowEvent::ScaleFactorChanged { .. } => crate::dialog_fit::refit(&me),
        _ => {}
    });
    Ok(w)
}

/// So lange wartet der Start höchstens auf das Ende des alten Browser-Prozesses.
const OLD_BROWSER_WAIT: Duration = Duration::from_secs(8);

/// Läuft vom Vorgänger (Update, Neustart) noch der Browser-Prozess der WebView2 mit anderen
/// Startargumenten, lehnt sie jedes neue Fenster ab. Er hält `lockfile` exklusiv offen.
fn wait_for_old_browser(data_dir: &Path) {
    let lock = data_dir.join("EBWebView").join("lockfile");
    let held = || std::fs::OpenOptions::new().write(true).open(&lock).is_err_and(|e| e.kind() != std::io::ErrorKind::NotFound);
    let t0 = Instant::now();
    while held() && t0.elapsed() < OLD_BROWSER_WAIT {
        std::thread::sleep(Duration::from_millis(50));
    }
    if t0.elapsed() > Duration::from_millis(500) {
        crate::applog::note(format!("Auf das Ende der alten Oberfläche gewartet: {} ms", t0.elapsed().as_millis()));
    }
}

/// Alle Fenster anlegen (unsichtbar). Fehlschläge landen im Log; ohne Panel startet die
/// App nicht.
pub fn create_all(app: &AppHandle, english: bool, core_costs: bool) -> tauri::Result<()> {
    if let Ok(dir) = app.path().app_local_data_dir() {
        wait_for_old_browser(&dir);
    }
    overlay(app, PANEL, "Agent Deck", (900.0, 300.0))?;
    overlay(app, HANDLE, "Agent Deck Griff", (152.0, 30.0))?;
    let tip = overlay(app, TOOLTIP, "Agent Deck Tooltip", (360.0, 120.0))?;
    tip.set_ignore_cursor_events(true)?;
    crate::account_list::create(app)?;
    // Bühne der Standby-Ablage: über der ganzen Arbeitsfläche, klickt durch, bis der Zeiger
    // auf einer Marke, der Karte oder dem Griff steht (`standby.rs`).
    let stage = overlay(app, STANDBY, "Agent Deck Ablage", (1920.0, 1040.0))?;
    stage.set_ignore_cursor_events(true)?;
    // Kompakt eine Spalte (480); „Erweitert“ zieht es auf zwei Spalten (960) auf. Die
    // Maße hier sind nur der Start, useDialogFit setzt Breite und Inhaltshöhe.
    dialog(app, SETTINGS, if english { "Settings" } else { "Einstellungen" }, (480.0, 572.0))?;
    dialog(app, TICKET, "Ticket", (380.0, 150.0))?;
    dialog(app, KEYS, if english { "Shortcuts" } else { "Tastenkürzel" }, (500.0, 250.0))?;
    // Hat eine Erweiterung die freie Kachel, bliebe dieses Fenster für immer verborgen.
    if core_costs {
        companion(app, COSTS, if english { "Agent Deck token cost" } else { "Agent Deck Tokenkosten" }, (600.0, 400.0))?;
    }
    companion(app, DICTATION, if english { "Agent Deck dictation" } else { "Agent Deck Diktat" }, (420.0, 44.0))?;
    Ok(())
}

pub fn get(app: &AppHandle, label: &str) -> Option<WebviewWindow> {
    app.get_webview_window(label)
}

static HWNDS: OnceLock<Mutex<HashMap<String, isize>>> = OnceLock::new();

/// HWND eines eigenen Fensters als Zahl (0 = keins). Gemerkt: die Abfrage geht sonst
/// jedes Mal über den Hauptthread.
pub fn raw_hwnd(app: &AppHandle, label: &str) -> isize {
    let cache = HWNDS.get_or_init(Mutex::default);
    if let Some(h) = cache.lock().ok().and_then(|c| c.get(label).copied()) {
        return h;
    }
    let h = get(app, label).and_then(|w| w.hwnd().ok()).map_or(0, |h| h.0 as isize);
    if h != 0
        && let Ok(mut c) = cache.lock()
    {
        c.insert(label.to_string(), h);
    }
    h
}

/// Einen Dialog auf die gemeldete Inhaltshöhe (CSS-Pixel) bringen, damit er ohne
/// Rollbalken auskommt: er wächst und schrumpft mit dem Inhalt. Die Breite bleibt, außer
/// `width` ist angegeben. Nie größer als der Arbeitsbereich seines Monitors; ragt er unten
/// oder rechts hinaus, rückt er zurück.
pub fn fit_dialog(w: &WebviewWindow, height: f64, width: Option<f64>) -> tauri::Result<()> {
    crate::dialog_fit::fit(w, height, width)
}

/// Einen Dialog zeigen und nach vorn holen.
pub fn present(app: &AppHandle, label: &str) {
    if let Some(w) = get(app, label) {
        let _ = w.unminimize();
        let _ = w.set_always_on_top(true);
        let _ = w.show();
        crate::dialog_fit::shown(&w);
        let _ = w.set_focus();
    }
}

/// Einen Dialog aus der Reihe „immer oben“ nehmen, bis er das nächste Mal gezeigt wird
/// ([`present`]): er verdeckte sonst ein Fenster, das er selbst geöffnet hat (Anmeldung
/// eines Kontos im Terminal und im Browser).
pub fn step_back(app: &AppHandle, label: &str) {
    if let Some(w) = get(app, label) {
        let _ = w.set_always_on_top(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ohne Eintrag in den Rechten bekommt ein Fenster seinen Startwert, aber kein Ereignis
    /// mehr: das Kostenfenster schaltete so nie in die Ansicht der Kostentaste um.
    #[test]
    fn every_deck_window_may_hear_events() {
        let caps: serde_json::Value = serde_json::from_str(include_str!("../../capabilities/default.json")).unwrap();
        let allowed: Vec<&str> = caps["windows"].as_array().unwrap().iter().filter_map(|v| v.as_str()).collect();
        for label in [PANEL, HANDLE, TOOLTIP, SETTINGS, TICKET, KEYS, STANDBY, COSTS, crate::account_list::ACCOUNTS] {
            assert!(allowed.contains(&label), "{label} fehlt in capabilities/default.json");
        }
    }
}
