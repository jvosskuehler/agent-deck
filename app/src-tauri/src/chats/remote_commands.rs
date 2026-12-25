//! Die Befehle des Abschnitts „Server“ im Einstellungsfenster (docs/IPC.md). Alles, was
//! über ssh geht, läuft ohne die Sperre des Decks.

use std::path::Path;
use std::time::{Duration, Instant};

use deck_core::remote::host::Host;
use deck_core::remote::is_plain_path;
use deck_core::remote::probe::RemoteAction;
use deck_core::remote::ssh_config::KnownServer;
use deck_core::remote::view::RemoteView;
use deck_core::wsl::AgentEnv;
use deck_services::remote::setup::{copy_rules, folder_exists, probe};
use deck_services::remote::ssh::RealSsh;
use tauri::AppHandle;

use crate::applog::note;
use crate::poll;
use crate::state::{lock, shared};
use crate::wt_setup::Launcher as _;

type Res<T> = Result<T, String>;

/// So lange wartet das Einstellungsfenster auf ein Fenster der Einrichtung.
const STEP_MAX: Duration = Duration::from_secs(15 * 60);

/// So lange wartet das Entfernen auf den Server, bis dort alles beendet ist.
const LEAVE_MAX: Duration = Duration::from_secs(5);

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Res<T> + Send + 'static) -> Res<T> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())?
}

fn view(app: &AppHandle) -> RemoteView {
    lock(&shared(app).deck).remote_view()
}

fn check(app: &AppHandle, host: &Host) -> RemoteView {
    let found = probe(&RealSsh, host);
    lock(&shared(app).deck).finish_remote_check(host, found);
    poll::nudge(app);
    view(app)
}

#[tauri::command]
pub async fn get_remote(app: AppHandle) -> Res<RemoteView> {
    let s = shared(&app);
    let d = lock(&s.deck);
    if let Some(h) = d.remote.hub.as_ref().filter(|_| d.remote.env.is_some()) {
        h.peek();
    }
    Ok(d.remote_view())
}

/// Vorschläge für das Feld „Server“.
#[tauri::command]
pub async fn remote_known() -> Res<Vec<KnownServer>> {
    blocking(|| Ok(deck_services::remote::known::known_servers(&deck_core::paths::home_dir().join(".ssh")))).await
}

#[tauri::command]
pub async fn remote_check(app: AppHandle, host: String) -> Res<RemoteView> {
    let host = lock(&shared(&app).deck).begin_remote_check(&host)?;
    blocking(move || Ok(check(&app, &host))).await
}

/// Ein Schritt der Einrichtung im eigenen Fenster; ist es zu, wird neu geprüft.
#[tauri::command]
pub async fn remote_step(app: AppHandle, host: String, action: RemoteAction) -> Res<RemoteView> {
    blocking(move || {
        let mut host = Host::parse(&host).map_err(String::from)?;
        if action == RemoteAction::Login {
            // Eine Anmeldung braucht das Programm dort; nach einem Update fehlt es vielleicht noch.
            let (remote, hub) = {
                let s = shared(&app);
                let d = lock(&s.deck);
                (d.remote.env.as_ref().and_then(AgentEnv::remote).cloned().ok_or("REMOTE_NOT_CONFIGURED")?, d.remote.hub.clone().ok_or("REMOTE_NOT_CONFIGURED")?)
            };
            hub.ensure_programs(&remote)?;
            // Im Feld steht vielleicht schon ein anderer Server.
            host = remote.host;
        }
        let (line, done) = {
            let s = shared(&app);
            let mut d = lock(&s.deck);
            let done = d.paths.app_dir.join(format!("remote_step_{}.done", std::process::id()));
            let line = d.remote_step_line(action, &host, &done);
            (line, done)
        };
        let _ = std::fs::remove_file(&done);
        note(format!("Server einrichten: {action:?} in eigenem Fenster"));
        if !crate::launcher::ProcessLauncher.launch(&line) {
            return Err("REMOTE_WINDOW_FAILED".into());
        }
        crate::ui_windows::step_back(&app, crate::ui_windows::SETTINGS);
        let until = Instant::now() + STEP_MAX;
        while !done.exists() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(300));
        }
        let _ = std::fs::remove_file(&done);
        Ok(check(&app, &host))
    })
    .await
}

#[tauri::command]
pub async fn remote_set_mode(app: AppHandle, on: bool) -> Res<RemoteView> {
    lock(&shared(&app).deck).set_remote_mode(on)?;
    poll::nudge(&app);
    Ok(view(&app))
}

#[tauri::command]
pub async fn remote_set_repos(app: AppHandle, path: String) -> Res<RemoteView> {
    blocking(move || {
        let s = shared(&app);
        let (remote, lang) = {
            let d = lock(&s.deck);
            (d.remote.env.as_ref().and_then(AgentEnv::remote).cloned().ok_or("REMOTE_NOT_CONFIGURED")?, d.lang)
        };
        // `~` meint das Home auf dem Server.
        let full = path.trim().strip_prefix('~').map_or_else(|| path.trim().to_string(), |rest| format!("{}{rest}", remote.home));
        let full = full.trim_end_matches('/').to_string();
        if !is_plain_path(&full) || !folder_exists(&RealSsh, &remote.host, &full)? {
            return Err(lang.l("Diesen Ordner gibt es auf dem Server nicht", "This folder does not exist on the server").into());
        }
        lock(&s.deck).set_remote_repos(&full)?;
        Ok(view(&app))
    })
    .await
}

/// Eigene Regeln, Skills und Erinnerungen mitnehmen; liefert die Zahl der Dateien.
#[tauri::command]
pub async fn remote_copy_rules(app: AppHandle) -> Res<usize> {
    blocking(move || {
        let s = shared(&app);
        let (remote, hub, root) = {
            let d = lock(&s.deck);
            let remote = d.remote.env.as_ref().and_then(AgentEnv::remote).cloned().ok_or("REMOTE_NOT_CONFIGURED")?;
            (remote, d.remote.hub.clone().ok_or("REMOTE_NOT_CONFIGURED")?, d.repos_root.clone())
        };
        let root = root.map(|r| r.to_string_lossy().into_owned()).unwrap_or_default();
        hub.ensure_programs(&remote)?;
        let n = copy_rules(&RealSsh, &remote, &hub.stamp()?, &deck_core::paths::claude_dir(), Path::new(&root).to_str().unwrap_or_default())?;
        note(format!("Server: {n} Dateien mit Regeln und Erinnerungen kopiert"));
        Ok(n)
    })
    .await
}

#[tauri::command]
pub async fn remote_remove(app: AppHandle) -> Res<RemoteView> {
    blocking(move || {
        let until = Instant::now() + LEAVE_MAX;
        while lock(&shared(&app).deck).leave_server()? && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(100));
        }
        lock(&shared(&app).deck).remove_remote()?;
        poll::nudge(&app);
        Ok(view(&app))
    })
    .await
}
