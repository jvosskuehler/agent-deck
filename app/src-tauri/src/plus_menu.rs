//! Rechtsklick auf die ＋-Karte: natives Menü, in jeder Reihe dasselbe.
//!
//! ```text
//! ★ <angehefteter Ordner>     neue Session dort
//! ───
//! Letzte Sessions ▸           die 50 neuesten Claude-Sessions, „Titel · Ordner“, fortsetzen
//! Neue Session in ▸           Repos unter dem Repos-Ordner, je ▸ Starten / Anheften
//! Anderer Ordner …            Ordner-Dialog, dann starten
//! Neue Windows-Session ▸      dasselbe in der zweiten Umgebung (`second_env.rs`), falls es
//!                             eine gibt: Ordner der Reihe, angeheftete, Repos, anderer
//! Lösen ▸                     angeheftete Ordner
//! ```
//!
//! Im Remote-Modus (`remote.rs`) sind Ordner und Repos die des Servers, und statt
//! „Anderer Ordner …“ steht dort „Auf dem Laptop starten ▸“ mit den hiesigen.
//!
//! „Letzte Sessions“ mischt beide Umgebungen und setzt jede dort fort, wo sie lief. Ein
//! Ordner, den eine Umgebung nicht öffnen kann, steht grau da.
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
use deck_core::recent_sessions::{RECENT_FIRST, RECENT_MAX, RecentCache, RecentSession, label, merged, recent};
use deck_core::restore::Env;
use deck_core::start_folders::{folder_name, pinned, repos_in, same_folder};
use deck_core::wsl::AgentEnv;
use tauri::menu::{ContextMenu, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::{AppHandle, Wry};

use crate::menu::{item, popup};
use crate::second_env::{projects_of, readable, starts_in};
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
    /// Die eingestellte Umgebung und die zweite daneben.
    env: AgentEnv,
    other: Option<AgentEnv>,
    /// Der Server, falls eingerichtet, und ob neue Agenten dort starten.
    remote: Option<AgentEnv>,
    remote_mode: bool,
    /// Ordner der Reihe, in der das ＋ startet.
    here: Option<String>,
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
        env: d.env.clone(),
        other: d.other.clone(),
        remote: d.remote.env.clone(),
        remote_mode: d.remote_mode(),
        here: d.default_folder(),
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
    remote_repos: Vec<String>,
}

static SCAN: Mutex<Option<Scan>> = Mutex::new(None);

/// Gelesene Transcripts je Umgebung.
#[derive(Default)]
struct Caches {
    default: RecentCache,
    other: RecentCache,
    remote: RecentCache,
}

fn scan(inp: &Input, caches: &mut Caches, limit: usize) -> Scan {
    let none = HashSet::new();
    let mut lists = vec![recent(&mut caches.default, inp.env.kind(), &inp.projects, &inp.summaries, &none, limit)];
    if let Some(o) = &inp.other
        && readable(o)
        && let Some(projects) = projects_of(o)
    {
        lists.push(recent(&mut caches.other, o.kind(), &projects, &inp.summaries, &none, limit));
    }
    if let Some(projects) = inp.remote.as_ref().and_then(projects_of) {
        lists.push(recent(&mut caches.remote, Env::Remote, &projects, &inp.summaries, &none, limit));
    }
    let repos_of = |root: Option<&Path>| root.map(repos_in).unwrap_or_default().iter().map(|p| p.to_string_lossy().into_owned()).collect();
    let remote_root = inp.remote.as_ref().and_then(AgentEnv::remote).map(|r| PathBuf::from(r.to_windows(&r.repos_root)));
    Scan { sessions: merged(lists), repos: repos_of(inp.repos_root.as_deref()), remote_repos: repos_of(remote_root.as_deref()) }
}

/// Hält [`SCAN`] frisch. Einmal beim Start. Der erste Durchgang liest wenige Sessions, damit
/// das Menü gleich etwas hat; danach kostet jeder nur, was sich geändert hat.
pub fn start(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        let mut caches = Caches::default();
        let first = scan(&input(&app), &mut caches, RECENT_FIRST);
        *lock(&SCAN) = Some(first);
        loop {
            let inp = input(&app);
            // Offene fallen erst im Menü heraus: so viele mehr lesen, wie offen sind.
            let fresh = scan(&inp, &mut caches, RECENT_MAX + inp.open.len());
            *lock(&SCAN) = Some(fresh);
            std::thread::sleep(Duration::from_secs(REFRESH_S));
        }
    });
}

/// Ein Eintrag, der in `env` eine neue Session in `folder` startet; grau, wenn es den Ordner
/// nicht mehr gibt oder `env` ihn nicht öffnen kann.
fn start_item(app: &AppHandle, default: &AgentEnv, env: &AgentEnv, folder: &str, text: &str) -> tauri::Result<MenuItem<Wry>> {
    let usable = starts_in(default, env, folder) && Path::new(folder).is_dir();
    MenuItem::with_id(app, MenuAction::NewIn(env.kind(), folder.to_string()).id(), text, usable, None::<&str>)
}

/// Ein langes Menü rollt, statt den Monitor zu füllen (`deck_win::menu_height`).
fn limit_height(menu: &Submenu<Wry>) {
    let work = deck_win::mouse_hook::cursor().and_then(|(x, y)| deck_win::monitor::work_area(x, y));
    let Some(work) = work else { return };
    let done = menu.hpopupmenu().map_err(|e| e.to_string());
    let done = done.and_then(|h| deck_win::menu_height::limit(h, deck_win::menu_height::max_height(work.height())).map_err(|e| e.to_string()));
    if let Err(e) = done {
        crate::applog::note(format!("Menühöhe nicht begrenzt: {e}"));
    }
}

/// Liegt der Ordner im Spiegel des Servers?
fn on_server(inp: &Input, folder: &str) -> bool {
    inp.remote.as_ref().is_some_and(|r| r.opens(folder))
}

/// „Neue Windows-Session ▸“ bzw. „Neue WSL-Session ▸“.
fn other_menu(app: &AppHandle, inp: &Input, env: &AgentEnv, repos: &[String]) -> tauri::Result<Submenu<Wry>> {
    let name = env.kind().label();
    let title = match (*env == inp.env, inp.lang.is_english()) {
        (true, _) => inp.lang.l("Auf dem Laptop starten", "Start on this computer").to_string(),
        (false, true) => format!("New {name} session"),
        (false, false) => format!("Neue {name}-Session"),
    };
    let sub = Submenu::with_id(app, format!("p-env-{}", env.kind().key()), title, true)?;
    if let Some(here) = &inp.here {
        sub.append(&start_item(app, &inp.env, env, here, &name_of(here))?)?;
        sub.append(&PredefinedMenuItem::separator(app)?)?;
    }
    let is_here = |p: &str| inp.here.as_deref().is_some_and(|h| same_folder(h, p));
    let pins: Vec<&String> = inp.pins.iter().filter(|p| !is_here(p) && !on_server(inp, p)).collect();
    for p in &pins {
        sub.append(&start_item(app, &inp.env, env, p, &format!("★ {}", name_of(p)))?)?;
    }
    if !pins.is_empty() {
        sub.append(&PredefinedMenuItem::separator(app)?)?;
    }
    let rest: Vec<&String> = repos.iter().filter(|r| !is_here(r) && !pins.iter().any(|p| same_folder(p, r))).collect();
    for r in &rest {
        sub.append(&start_item(app, &inp.env, env, r, &name_of(r))?)?;
    }
    if !rest.is_empty() {
        sub.append(&PredefinedMenuItem::separator(app)?)?;
    }
    sub.append(&item(app, inp.lang.l("Anderer Ordner …", "Other folder …"), MenuAction::OtherFolder(env.kind()))?)?;
    limit_height(&sub);
    Ok(sub)
}

fn build(app: &AppHandle) -> tauri::Result<Menu<Wry>> {
    let inp = input(app);
    let l = |de: &'static str, en: &'static str| inp.lang.l(de, en);
    // Vor dem ersten Lauf des Threads (Rechtsklick gleich nach dem Start) direkt lesen.
    let cached = lock(&SCAN).clone();
    let Scan { sessions, repos, remote_repos } = cached.unwrap_or_else(|| scan(&inp, &mut Caches::default(), RECENT_FIRST));
    let sessions: Vec<RecentSession> = sessions.into_iter().filter(|s| !inp.open.contains(&s.id)).take(RECENT_MAX).collect();

    // Die Umgebung, in der das ＋ startet, mit ihren Repos und angehefteten Ordnern.
    let (start, main_repos) = match &inp.remote {
        Some(r) if inp.remote_mode => (r, &remote_repos),
        _ => (&inp.env, &repos),
    };
    let env = inp.env.kind();
    let menu = Menu::new(app)?;
    let pins: Vec<&String> = inp.pins.iter().filter(|p| on_server(&inp, p) == (start.kind() == Env::Remote)).collect();
    for p in &pins {
        // Ein verschwundener Ordner bleibt sichtbar (lösen kann man ihn nur so), startet aber nicht.
        menu.append(&start_item(app, &inp.env, start, p, &format!("★ {}", name_of(p)))?)?;
    }
    if !pins.is_empty() {
        menu.append(&PredefinedMenuItem::separator(app)?)?;
    }

    let recent_menu = Submenu::with_id(app, "p-recent", l("Letzte Sessions", "Recent sessions"), true)?;
    for s in &sessions {
        recent_menu.append(&item(app, &label(s, env), MenuAction::Resume(s.env, s.id.clone(), s.cwd.clone()))?)?;
    }
    if sessions.is_empty() {
        recent_menu.append(&disabled(app, l("Keine", "None"))?)?;
    }
    limit_height(&recent_menu);
    menu.append(&recent_menu)?;

    let new_in = Submenu::with_id(app, "p-new", l("Neue Session in", "New session in"), true)?;
    for (i, r) in main_repos.iter().enumerate() {
        let sub = Submenu::with_id(app, format!("p-repo-{i}"), name_of(r), true)?;
        sub.append(&start_item(app, &inp.env, start, r, l("Starten", "Start"))?)?;
        let pin = if inp.pins.iter().any(|p| same_folder(p, r)) {
            item(app, l("Lösen", "Unpin"), MenuAction::Unpin(r.clone()))?
        } else {
            item(app, l("Anheften", "Pin"), MenuAction::Pin(r.clone()))?
        };
        sub.append(&pin)?;
        new_in.append(&sub)?;
    }
    if main_repos.is_empty() {
        let none = if start.kind() == Env::Remote { l("Keine Repos auf dem Server", "No repos on the server") } else { l("Kein Repos-Ordner", "No repos folder") };
        new_in.append(&disabled(app, none)?)?;
    }
    menu.append(&new_in)?;
    if start.kind() == Env::Remote {
        menu.append(&other_menu(app, &inp, &inp.env, &repos)?)?;
    } else {
        menu.append(&item(app, l("Anderer Ordner …", "Other folder …"), MenuAction::OtherFolder(env))?)?;
    }
    if let Some(o) = &inp.other {
        menu.append(&other_menu(app, &inp, o, &repos)?)?;
    }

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

/// ＋ oder die Taste „Neuer Agent“ (`win` = `None`: im zuletzt benutzten Block). Ist der
/// Server im Remote-Modus nicht zu erreichen, entscheidet ein kleines Menü.
pub fn new_agent(app: &AppHandle, win: Option<String>) {
    let s = shared(app);
    let (lang, win) = {
        let mut d = lock(&s.deck);
        let Some(win) = win.or_else(|| d.block_here()) else {
            return crate::applog::note("Neuer Agent: kein Block offen, nichts gestartet");
        };
        if !d.remote_offline() {
            d.create_agent(&win, crate::now());
            drop(d);
            return crate::poll::nudge(app);
        }
        (d.lang, win)
    };
    let offline = || {
        let menu = Menu::new(app)?;
        menu.append(&disabled(app, lang.l("Der Server ist nicht erreichbar", "The server cannot be reached"))?)?;
        menu.append(&PredefinedMenuItem::separator(app)?)?;
        let here = lock(&s.deck).env.kind();
        menu.append(&item(app, lang.l("Auf dem Laptop starten", "Start on this computer"), MenuAction::StartAt(here, win.clone()))?)?;
        menu.append(&item(app, lang.l("Auf dem Server starten, sobald er da ist", "Start on the server once it is back"), MenuAction::StartAt(Env::Remote, win.clone()))?)?;
        Ok(Some(menu))
    };
    popup(app, "＋", offline());
}

/// Titel des Ordner-Dialogs; `refused` = der eben gewählte Ordner geht in `env` nicht.
fn pick_title(lang: Lang, env: Env, refused: bool) -> String {
    let name = env.label();
    match (refused, lang.is_english()) {
        (false, _) => lang.l("Ordner für die neue Session", "Folder for the new session").to_string(),
        (true, false) => format!("Dieser Ordner geht unter {name} nicht, bitte einen anderen wählen"),
        (true, true) => format!("This folder does not work on {name}, please choose another one"),
    }
}

/// „Anderer Ordner …“: Ordner-Dialog, dann dort starten. Geht der Ordner in `env` nicht,
/// sagt es der Dialog und fragt noch einmal. Läuft auf dem Thread von `menu::handle`,
/// nicht auf dem Hauptthread.
pub fn pick_and_start(app: &AppHandle, env: Env) {
    let mut refused = false;
    loop {
        let (title, start) = {
            let s = shared(app);
            let d = lock(&s.deck);
            let repos = d.repos_root.clone().filter(|p| d.can_start(env, &p.to_string_lossy()));
            (pick_title(d.lang, env, refused), repos.or_else(|| std::env::var_os("USERPROFILE").map(PathBuf::from)))
        };
        // Ohne Besitzer: das Panel klappt nach dem Menü weg, ein Dialog daran ginge mit.
        let folder = match deck_win::folder_pick::pick_folder(0, &title, start.as_deref()) {
            Ok(Some(folder)) => folder.to_string_lossy().into_owned(),
            Ok(None) => return,
            Err(e) => return crate::applog::note(format!("Ordner-Dialog: {e}")),
        };
        let s = shared(app);
        let mut d = lock(&s.deck);
        if d.can_start(env, &folder) {
            d.start_in(env, &folder, crate::now());
            drop(d);
            return crate::poll::nudge(app);
        }
        refused = true;
    }
}
