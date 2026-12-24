//! Die App des Agent Decks: Fenster, Andocken, Windows-Terminal-Host, Poll-Takt,
//! Befehle der Oberfläche.
//!
//! Rechnung in `deck-core`, Win32 in `deck-win`, Hintergrunddienste in `deck-services`
//! (Einbaustellen in `services.rs`). Andere Ausgaben bauen über [`extension`] an; diese
//! hier startet ohne Erweiterung (`main.rs`).

pub mod account_auto;
pub mod account_commands;
pub mod account_list;
pub mod account_menu;
pub mod account_moves;
pub mod background_chats;
pub mod accounts;
pub mod summary_account;
pub mod actions;
pub mod agent_env;
mod second_env;
pub mod appearance;
pub mod auto_compact;
pub mod app_paths;
pub mod applog;
pub mod border_layers;
pub mod closed_reopen;
pub mod crash_resume;
pub mod commands;
pub mod cost_window;
pub mod costs;
pub mod deck;
pub mod dictation;
pub mod dictation_key;
pub mod dictation_samples;
pub mod dictation_text;
pub mod dictation_window;
pub mod dialog_fit;
pub mod dock;
pub mod dock_drag;
pub mod extension;
pub mod focus_heir;
pub mod agent_windows;
pub mod autoscroll;
pub mod folder_start;
pub mod group_shadow;
pub mod hotkey;
pub mod instance_guard;
pub mod launcher;
pub mod menu;
pub mod model_fallback;
pub mod native;
pub mod orphans;
pub mod updater;
pub mod worktree_cleanup;
pub mod panel_skin;
pub mod peek_scroll;
pub mod plus_menu;
pub mod poll;
pub mod refs_files;
pub mod remote;
pub mod remote_commands;
mod remote_picture;
pub mod reserve_agent;
pub mod restore;
pub mod restore_sync;
pub mod services;
pub mod settings;
pub mod standby;
pub mod standby_drag;
pub mod standby_grip;
pub mod standby_info;
pub mod standby_live;
pub mod standby_park;
pub mod standby_peek;
pub mod standby_press;
pub mod standby_reorder;
pub mod standby_rescue;
pub mod standby_return;
pub mod state;
pub mod status_glow;
pub mod ticket;
pub mod ticket_dialog;
pub mod tooltip;
pub mod ui_watch;
pub mod ui_windows;
pub mod window_sync;
pub mod worker;
pub mod wt_host;
pub mod wt_setup;
pub mod wt_sharp;
pub mod wt_tiles;
pub mod wt_gap;

#[cfg(test)]
mod testing;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_account_close;
#[cfg(test)]
mod tests_background_chats;
#[cfg(test)]
mod tests_account_due;
#[cfg(test)]
mod tests_account_login;
#[cfg(test)]
mod tests_account_restart;
#[cfg(test)]
mod tests_account_signed_out;
#[cfg(test)]
mod tests_account_settle;
#[cfg(test)]
mod tests_account_stalled;
#[cfg(test)]
mod tests_accounts;
#[cfg(test)]
mod tests_model_limit;
#[cfg(test)]
mod tests_appearance;
#[cfg(test)]
mod tests_burst;
#[cfg(test)]
mod tests_compact;
#[cfg(test)]
mod tests_extension;
#[cfg(test)]
mod tests_head;
#[cfg(test)]
mod tests_query;
#[cfg(test)]
mod tests_refs;
#[cfg(test)]
mod tests_remote;
#[cfg(test)]
mod tests_reserve;
#[cfg(test)]
mod tests_restore;
#[cfg(test)]
mod tests_restore_dirs;
#[cfg(test)]
mod tests_restore_names;
#[cfg(test)]
mod tests_restore_queue;
#[cfg(test)]
mod tests_restore_shutdown;
#[cfg(test)]
mod tests_reopen_closed;
#[cfg(test)]
mod tests_resume;
#[cfg(test)]
mod tests_standby;
#[cfg(test)]
mod tests_folder_start;
#[cfg(test)]
mod tests_second_env;
#[cfg(test)]
mod tests_tiles;

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use deck_core::config::{FRONT_HOTKEYS, JUMP_HOTKEY};
use deck_services::heartbeat::{EndReason, mark_ended};
use deck_win::effects::{Desktop, HelperConsole, Processes, Win32Desktop, Win32Processes};
use tauri::{Manager, RunEvent};

use crate::app_paths::Paths;
use crate::applog::note;
use crate::deck::Deck;
use crate::dock::DockCtl;
use crate::services::Services;
use crate::state::AppState;
use crate::worker::Worker;
use crate::wt_host::WtHost;
use crate::wt_setup::WtEffects;

/// Unix-Sekunden als Float, wie `ts` in den Zustandsdateien.
pub fn now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

/// Das Deck starten. `context` kommt aus `tauri::generate_context!()` der Binärdatei
/// (ihr `tauri.conf.json`, ihre Oberfläche), `extensions` sind die Anbauten dieser
/// Ausgabe (`extension.rs`); die Team-Ausgabe übergibt keine.
pub fn run_with(context: tauri::Context<tauri::Wry>, extensions: Vec<Box<dyn extension::DeckExtension>>) {
    // Wurde das Deck aus einem Agentenfenster gestartet, trägt es dessen Herkunftsmarke;
    // alles, was es selbst startet (auch Windows Terminal), gälte sonst als Prozess dieses
    // Agenten (`deck_core::orphans::marker`) und würde mit ihm beendet.
    // SAFETY: ganz am Anfang, bevor irgendein anderer Thread läuft.
    unsafe { std::env::remove_var(deck_core::orphans::MARKER_VAR) };
    // Ebenso das Konto dieses Agenten: zeigt `CLAUDE_CONFIG_DIR` in den Ordner eines
    // weiteren Kontos, hielte das Deck den für den des Hauptkontos.
    let inherited = std::env::var_os("CLAUDE_CONFIG_DIR").filter(|d| deck_core::accounts::is_account_dir(std::path::Path::new(d), &deck_core::paths::app_dir()));
    // SAFETY: wie oben, noch läuft kein anderer Thread.
    unsafe {
        std::env::remove_var(deck_core::accounts::ENV_LABEL);
        std::env::remove_var(deck_core::accounts::ENV_ID);
        if inherited.is_some() {
            std::env::remove_var("CLAUDE_CONFIG_DIR");
        }
    }
    let paths = Paths::from_env();
    let log = applog::install(&paths.app_dir);
    // Ein Absturz steht im Herzschlag, damit er sich von einem Beenden unterscheiden lässt
    // (auch im Release mit panic=abort läuft der Hook vorher).
    let dir = paths.app_dir.clone();
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        mark_ended(&dir, EndReason::Panic, now());
        prev(info);
    }));
    note(format!("--- Start agent-deck {} (pid {}), Log {} ---", env!("CARGO_PKG_VERSION"), std::process::id(), log.display()));
    if inherited.is_some() {
        note("CLAUDE_CONFIG_DIR zeigte auf den Ordner eines weiteren Kontos (aus einem Agentenfenster gestartet): nicht übernommen");
    }
    // Agenten in WSL: Claudes Ordner (Einstellungen, Transcripts) liegt in der Distro.
    let env = agent_env::resolve(&paths.app_dir, &deck_services::wsl_cli::WslExe);
    let paths = paths.with_claude_dir(agent_env::claude_dir(&env));
    let other = agent_env::second(&paths.app_dir, &env);
    // Hängt ein laufendes Deck, übernimmt dieser Start, statt sein Signal an die tote
    // Instanz weiterzugeben (Einzelinstanz-Sperre) und still zu enden.
    instance_guard::take_over_if_stuck(&paths.app_dir);
    // Gleiche Kennung wie die Startmenü-Verknüpfung, damit Windows beides zusammenführt.
    if let Err(e) = deck_win::taskbar::set_process_app_id(deck_services::shortcut::APP_ID) {
        note(format!("App-Kennung nicht gesetzt: {e}"));
    }
    app_paths::prepare(&paths);
    let bin = paths.exe_dir.clone();
    std::thread::spawn(move || match deck_services::worker::lost::resume_after_start(&bin) {
        Ok(None) => {}
        Ok(Some(all)) => note(format!("Arbeiter nach dem Start geprüft, verlorene fortgesetzt: {}", if all { "ja" } else { "nicht alle, siehe deck-worker list" })),
        Err(e) => note(format!("Verlorene Arbeiter nicht fortgesetzt: {e}")),
    });
    let desktop: Arc<dyn Desktop> = Arc::new(Win32Desktop);
    let procs: Arc<dyn Processes> = Arc::new(Win32Processes);
    let fx = WtEffects {
        desktop: desktop.clone(),
        procs,
        console: Arc::new(HelperConsole::beside_exe()),
        launcher: Arc::new(launcher::ProcessLauncher),
    };
    let setup = wt_setup::real_setup(&paths.app_dir, &paths.state_dir, paths.wt_agent_script(), (&env, other.as_ref()), (&paths.wsl_launcher(), &paths.wt_agent_sh()));
    let wt = WtHost::new(setup, fx, Worker::spawn("wt-host"), now);
    let host_map = wt.host_map();
    let frame_hold = wt.frame_hold();
    let agent_group = deck_win::taskbar::TaskbarGroup {
        app_id: deck_core::wt::TASKBAR_APP_ID.into(),
        icon: paths.agent_icon(),
        name: deck_core::wt::TASKBAR_NAME.into(),
    };
    let lang = deck_core::i18n::Lang::from_settings(&paths.claude_settings);
    let services = Services::system(&paths, lang, Arc::new(poll::wake), &env, other.as_ref());
    let ext = extension::Extensions::new(extensions);
    for e in ext.iter() {
        note(format!("Erweiterung {} geladen", e.name()));
    }
    let mut services = services;
    services.start_updater(&paths, ext.self_update());
    let mut deck = Deck::new(paths.clone(), wt, desktop.clone(), services);
    deck.other_settings = other.as_ref().filter(|e| e.wsl().is_none()).map(|_| deck_core::claude::settings::settings_path());
    deck.other = other;
    deck.ext = ext.clone();
    deck.mono = Some(standby::mono);
    deck.ensure_home_terminal();
    deck.start_remote();
    // Vor der Ablage: sie liest `standby.json`, in die das Wiederherstellen Weggelegte einträgt.
    deck.plan_restore(now());
    let edge = deck.dock_edge();
    let along = deck_core::dock::saved_along(&deck.store.settings);
    let mut dock_ctl = DockCtl::new(edge, along);
    dock_ctl.free = deck_core::dock::saved_free(&deck.store.settings);
    dock_ctl.zoom_user = deck_core::dock::saved_zoom(&deck.store.settings);
    // Wie Python: fehlt der Schlüssel, gilt die Vorgabe; ein leerer Wert schaltet ab.
    let combo = match deck.store.settings.get("jump_hotkey") {
        Some(serde_json::Value::String(s)) => s.clone(),
        _ => JUMP_HOTKEY.to_string(),
    };
    let front_combos = deck_core::front::combos(deck.store.settings.get("front_hotkeys"), &FRONT_HOTKEYS);
    let new_agent_combo =
        deck_core::shortcuts::single(&deck.store.settings, "new_agent_hotkey", deck_core::config::NEW_AGENT_HOTKEY);
    let fullscreen_combo =
        deck_core::shortcuts::single(&deck.store.settings, "fullscreen_hotkey", deck_core::config::FULLSCREEN_HOTKEY);
    let reopen_combo =
        deck_core::shortcuts::single(&deck.store.settings, "reopen_closed_hotkey", deck_core::config::REOPEN_CLOSED_HOTKEY);
    let core_costs = !ext.own_free_tile();
    let costs_combo = deck_core::shortcuts::single(&deck.store.settings, "costs_hotkey", deck_core::config::COSTS_HOTKEY);
    let middle_scroll =
        deck.store.settings.get(deck_core::autoscroll::SETTING).and_then(serde_json::Value::as_bool).unwrap_or(true);
    let repos_problem = {
        let state = deck_core::deck_settings::repos_state(deck_core::deck_settings::repos_root_local(&deck.store.settings).as_deref());
        (state != deck_core::deck_settings::ReposState::Ok).then_some(state)
    };
    let english = deck.lang.is_english();
    let standby_keys = [
        deck_core::shortcuts::single(&deck.store.settings, "standby_left_hotkey", deck_core::config::STANDBY_LEFT_HOTKEY),
        deck_core::shortcuts::single(&deck.store.settings, "standby_right_hotkey", deck_core::config::STANDBY_RIGHT_HOTKEY),
        deck_core::shortcuts::single(&deck.store.settings, "standby_back_hotkey", deck_core::config::STANDBY_BACK_HOTKEY),
    ];
    let standby_ctl = standby::StandbyCtl::new(&paths.app_dir, true, english);
    let watch_dir = paths.app_dir.clone();
    let state = Arc::new(AppState {
        deck: Mutex::new(deck),
        dock: Mutex::new(dock_ctl),
        tip: Mutex::default(),
        last_view: Mutex::new(None),
        menu_open: AtomicBool::new(false),
        restarting: AtomicBool::new(false),
        ticket_slot: Mutex::new(None),
        desktop: desktop.clone(),
        standby: Mutex::new(standby_ctl),
    });

    let core_handler: extension::InvokeHandler = Box::new(tauri::generate_handler![
        commands::get_view,
        commands::get_dock,
        commands::get_settings,
        commands::panel_content_size,
        commands::focus_slot,
        commands::close_slot,
        commands::create_agent,
        commands::show_tile_menu,
        commands::reorder_tiles,
        commands::reorder_blocks,
        commands::hover_tile,
        commands::tooltip_content_size,
        commands::dialog_content_size,
        commands::open_usage_page,
        commands::open_settings,
        commands::set_setting,
        commands::pick_folder,
        commands::restart_panel,
        commands::quit_deck,
        commands::focus_block,
        commands::get_ticket,
        commands::submit_ticket,
        commands::open_keys,
        commands::show_block_menu,
        commands::show_plus_menu,
        commands::panel_hold,
        commands::panel_drag,
        commands::get_standby,
        commands::standby_grab,
        account_commands::set_default_account,
        account_commands::set_agent_account,
        account_commands::move_agent_now,
        account_commands::add_account,
        account_commands::sign_in_account,
        account_commands::rename_account,
        account_commands::remove_account,
        account_list::account_list_toggle,
        account_list::account_list_size,
        account_list::account_list_ready,
        account_list::account_list_close,
        remote_commands::get_remote,
        remote_commands::remote_known,
        remote_commands::remote_check,
        remote_commands::remote_step,
        remote_commands::remote_set_mode,
        remote_commands::remote_set_repos,
        remote_commands::remote_copy_rules,
        remote_commands::remote_remove,
        costs::get_costs,
        costs::get_costs_popup,
        costs::close_costs_popup,
        dictation::orpheus_link,
        dictation_key::orpheus_pick_key,
        dictation_key::orpheus_cancel_pick,
        ui_watch::ui_pong,
    ]);
    let ext_handlers = ext.handlers();
    let setup_ext = ext.clone();

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            // Ein zweiter Start öffnet kein zweites Deck, er klappt dieses auf.
            let app = app.clone();
            std::thread::spawn(move || dock::reveal_for_request(&app));
        }))
        .plugin(tauri_plugin_opener::init())
        .manage(state)
        .on_menu_event(|app, event| {
            // Läuft auf dem Hauptthread: der darf nicht auf das Deck warten.
            let (app, id) = (app.clone(), event.id().0.clone());
            std::thread::spawn(move || menu::handle(&app, &id));
        })
        .invoke_handler(move |invoke| {
            // Befehle einer Erweiterung zuerst an sie, alle anderen an den Kern.
            let cmd = invoke.message.command();
            if let Some((_, handler)) = ext_handlers.iter().find(|(names, _)| names.contains(&cmd)) {
                return handler(invoke);
            }
            core_handler(invoke)
        })
        .setup(move |app| {
            let handle = app.handle();
            ui_windows::create_all(handle, english, core_costs)?;
            // Gleich nach den Fenstern: sie gehen schon im eingestellten Thema auf.
            appearance::start(handle);
            if let Some(why) = repos_problem {
                // Ohne brauchbaren Repos-Ordner zeigt das Deck nicht still ins Leere: das
                // Einstellungsfenster geht auf, mit Hinweis und hervorgehobener Zeile.
                note(format!("Repos-Ordner {why:?}: Einstellungen geöffnet"));
                ui_windows::present(handle, ui_windows::SETTINGS);
            }
            dock::start(handle);
            if core_costs {
                costs::start(handle);
            }
            dictation::start(handle);
            poll::start(handle);
            plus_menu::start(handle);
            hotkey::start(handle, combo);
            hotkey::start_front(handle, front_combos);
            hotkey::start_new_agent(handle, new_agent_combo);
            hotkey::start_fullscreen(handle, fullscreen_combo);
            hotkey::start_reopen_closed(handle, reopen_combo, host_map.clone());
            remote_picture::start(handle, host_map.clone());
            if core_costs {
                hotkey::listen(handle, costs_combo, "Kostentaste", cost_window::toggle);
            }
            autoscroll::start(desktop.clone(), host_map.clone(), middle_scroll);
            standby::start(handle);
            standby_live::start(handle);
            restore::watch_session_end(handle);
            let [left, right, back] = standby_keys;
            hotkey::listen(handle, left, "Ablage-links-Taste", |app| standby_park::park_front(app, deck_core::standby::Side::Left));
            hotkey::listen(handle, right, "Ablage-rechts-Taste", |app| standby_park::park_front(app, deck_core::standby::Side::Right));
            hotkey::listen(handle, back, "Ablage-zurück-Taste", standby_return::back_latest);
            focus_heir::start(desktop.clone(), host_map.clone());
            border_layers::start(desktop.clone(), host_map.clone(), frame_hold);
            agent_windows::start(desktop, host_map, Some(agent_group));
            ui_watch::start(handle, watch_dir);
            for e in setup_ext.iter() {
                if let Err(why) = e.setup(handle) {
                    note(format!("Erweiterung {}: Start gescheitert, läuft ohne sie weiter: {why}", e.name()));
                }
            }
            Ok(())
        })
        .build(context);
    let app_dir = paths.app_dir.clone();
    let app = match app {
        Ok(a) => a,
        Err(e) => {
            note(format!("Start fehlgeschlagen: {e}"));
            return;
        }
    };
    app.run(move |handle, event| {
        if let RunEvent::Exit = event {
            let s = handle.state::<state::Shared>();
            if s.restarting.load(std::sync::atomic::Ordering::SeqCst) {
                note("--- Panel-Ende (Neustart, Kind übernimmt) ---");
            } else {
                mark_ended(&app_dir, EndReason::Exit, now());
                note("--- Ende agent-deck ---");
            }
        }
    });
}
