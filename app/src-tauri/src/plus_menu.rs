//! Rechtsklick auf die ＋-Karte: natives Menü, in jeder Reihe dasselbe.
//!
//! ```text
//! ★ <angehefteter Ordner>     neue Session dort
//! ───
//! Letzte Sessions ▸           die 10 neuesten Claude-Sessions, „Titel · Ordner“, fortsetzen
//! Neue Session in ▸           Repos unter dem Repos-Ordner, je ▸ Starten / Anheften
//! Anderer Ordner …            Ordner-Dialog, dann starten
//! Lösen ▸                     angeheftete Ordner
//! ```
//!
//! Transcripts und Repos-Ordner liegen in WSL hinter `\\wsl.localhost`; sie zu lesen dauert
//! um 1 bis 2 s. Das tut ein Hintergrund-Thread alle [`REFRESH_S`], ohne die Sperre des
//! Decks; das Menü nimmt den letzten Stand und geht sofort auf.
//! Ausgeführt wird über `menu::handle` wie bei den anderen Menüs.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use deck_core::claude::summary_cache::summary_dir;
use deck_core::deck_settings::usable_repos_root;
use deck_core::i18n::Lang;
use deck_core::menu::MenuAction;
use deck_core::recent_sessions::{RECENT_MAX, RecentSession, label, recent};
use deck_core::start_folders::{folder_name, pinned, repos_in, same_folder};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::{AppHandle, Wry};

use crate::menu::{item, popup};
use crate::state::{lock, shared};

/// Was das Menü braucht, unter der Sperre eingesammelt.
struct Input {
    lang: Lang,
    pins: Vec<String>,
    repos_root: Option<PathBuf>,
    projects: PathBuf,
    summaries: PathBuf,
    /// Sessions mit Kachel: die bietet „Letzte Sessions“ nicht noch einmal an.
    open: HashSet<String>,
}

fn input(app: &AppHandle) -> Input {
    let s = shared(app);
    let d = lock(&s.deck);
    let open = d
        .shown_slots
        .iter()
        .filter_map(|slot| d.state_of(slot))
        .filter_map(|st| st.get("session_id").and_then(|v| v.as_str()).map(String::from))
        .collect();
    Input {
        lang: d.lang,
        pins: pinned(&d.store.settings),
        repos_root: usable_repos_root(&d.store.settings),
        projects: d.paths.projects_dir.clone(),
        summaries: summary_dir(&d.paths.state_dir),
        open,
    }
}

/// Eintrag zum Ordnernamen; `&` verdoppelt (sonst ein Tastenkürzel im Windows-Menü).
fn name_of(p: &str) -> String {
    folder_name(p).replace('&', "&&")
}

fn disabled(app: &AppHandle, label: &str) -> tauri::Result<MenuItem<Wry>> {
    MenuItem::new(app, label, false, None::<&str>)
}

/// So oft liest der Hintergrund-Thread neu (s).
const REFRESH_S: u64 = 30;

/// Der langsame Teil des Menüs, im Voraus gelesen.
#[derive(Clone)]
struct Scan {
    /// Neueste Sessions, offene eingeschlossen: die fallen erst beim Öffnen weg, so steht
    /// eine eben geschlossene sofort im Menü.
    sessions: Vec<RecentSession>,
    repos: Vec<String>,
}

static SCAN: Mutex<Option<Scan>> = Mutex::new(None);

fn scan(inp: &Input) -> Scan {
    Scan {
        sessions: recent(&inp.projects, &inp.summaries, &HashSet::new(), 2 * RECENT_MAX),
        repos: inp.repos_root.as_deref().map(repos_in).unwrap_or_default().iter().map(|p| p.to_string_lossy().into_owned()).collect(),
    }
}

/// Hält [`SCAN`] frisch. Einmal beim Start.
pub fn start(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || loop {
        let fresh = scan(&input(&app));
        *lock(&SCAN) = Some(fresh);
        std::thread::sleep(Duration::from_secs(REFRESH_S));
    });
}

fn build(app: &AppHandle) -> tauri::Result<Menu<Wry>> {
    let inp = input(app);
    let l = |de: &'static str, en: &'static str| inp.lang.l(de, en);
    // Vor dem ersten Lauf des Threads (Rechtsklick gleich nach dem Start) direkt lesen.
    let cached = lock(&SCAN).clone();
    let Scan { sessions, repos } = cached.unwrap_or_else(|| scan(&inp));
    let sessions: Vec<RecentSession> = sessions.into_iter().filter(|s| !inp.open.contains(&s.id)).take(RECENT_MAX).collect();

    let menu = Menu::new(app)?;
    for p in &inp.pins {
        // Ein verschwundener Ordner bleibt sichtbar (lösen kann man ihn nur so), startet aber nicht.
        let it = MenuItem::with_id(app, MenuAction::NewIn(p.clone()).id(), format!("★ {}", name_of(p)), Path::new(p).is_dir(), None::<&str>)?;
        menu.append(&it)?;
    }
    if !inp.pins.is_empty() {
        menu.append(&PredefinedMenuItem::separator(app)?)?;
    }

    let recent_menu = Submenu::with_id(app, "p-recent", l("Letzte Sessions", "Recent sessions"), true)?;
    for s in &sessions {
        recent_menu.append(&item(app, &label(s), MenuAction::Resume(s.id.clone(), s.cwd.clone()))?)?;
    }
    if sessions.is_empty() {
        recent_menu.append(&disabled(app, l("Keine", "None"))?)?;
    }
    menu.append(&recent_menu)?;

    let new_in = Submenu::with_id(app, "p-new", l("Neue Session in", "New session in"), true)?;
    for (i, r) in repos.iter().enumerate() {
        let sub = Submenu::with_id(app, format!("p-repo-{i}"), name_of(r), true)?;
        sub.append(&item(app, l("Starten", "Start"), MenuAction::NewIn(r.clone()))?)?;
        let pin = if inp.pins.iter().any(|p| same_folder(p, r)) {
            item(app, l("Lösen", "Unpin"), MenuAction::Unpin(r.clone()))?
        } else {
            item(app, l("Anheften", "Pin"), MenuAction::Pin(r.clone()))?
        };
        sub.append(&pin)?;
        new_in.append(&sub)?;
    }
    if repos.is_empty() {
        new_in.append(&disabled(app, l("Kein Repos-Ordner", "No repos folder"))?)?;
    }
    menu.append(&new_in)?;
    menu.append(&item(app, l("Anderer Ordner …", "Other folder …"), MenuAction::OtherFolder)?)?;

    if !inp.pins.is_empty() {
        let unpin = Submenu::with_id(app, "p-unpin", l("Lösen", "Unpin"), true)?;
        for p in &inp.pins {
            unpin.append(&item(app, &name_of(p), MenuAction::Unpin(p.clone()))?)?;
        }
        menu.append(&unpin)?;
    }
    Ok(menu)
}

/// Menü der ＋-Karte an der Zeigerposition. Blockiert, bis es zu ist.
pub fn show(app: &AppHandle) {
    popup(app, "＋", build(app).map(Some));
}

/// „Anderer Ordner …“: Ordner-Dialog, dann dort starten. Läuft auf
/// dem Thread von `menu::handle`, nicht auf dem Hauptthread.
pub fn pick_and_start(app: &AppHandle) {
    let (title, start) = {
        let s = shared(app);
        let d = lock(&s.deck);
        let start = d.repos_root.clone().or_else(|| std::env::var_os("USERPROFILE").map(PathBuf::from));
        (d.lang.l("Ordner für die neue Session", "Folder for the new session").to_string(), start)
    };
    // Ohne Besitzer: das Panel klappt nach dem Menü weg, ein Dialog daran ginge mit.
    match deck_win::folder_pick::pick_folder(0, &title, start.as_deref()) {
        Ok(Some(folder)) => {
            let s = shared(app);
            lock(&s.deck).start_in(&folder.to_string_lossy(), crate::now());
            crate::poll::nudge(app);
        }
        Ok(None) => {}
        Err(e) => crate::applog::note(format!("Ordner-Dialog: {e}")),
    }
}
