//! Agenten in beiden Umgebungen nebeneinander (`second_env.rs`, `wt_env.rs`) gegen
//! Attrappen: eingestellt ist WSL, einzelne laufen unter Windows, und umgekehrt.

use std::fs;

use deck_core::crash_resume::RESUME_DELAY_S;
use deck_core::restore::Env;
use deck_core::wsl::{AgentEnv, Wsl};
use deck_win::procs::ProcessInfo;
use serde_json::json;

use crate::tests::{Rig, clock, rig};
use crate::worker::Worker;
use crate::wt_host::WtHost;
use crate::wt_setup::WslLaunch;

const SID: &str = "f9cc922b-c282-46f1-afa7-97d71d17b0b9";
const SID2: &str = "0a1b2c3d-c282-46f1-afa7-97d71d17b0b9";

fn ubuntu() -> Wsl {
    Wsl::new("Ubuntu", "/home/dev", "/mnt/")
}

/// Ein Deck mit `default` als eingestellter und der jeweils anderen als zweiter Umgebung.
fn both(default: Env) -> Rig {
    let mut r = rig();
    let launch = Some(WslLaunch { wsl: ubuntu(), launcher: r"C:\deck\deck-wsl.exe".into(), script: "/mnt/c/deck/wt_agent.sh".into(), window_dir: r"C:\Users\dev".into() });
    let mut setup = r.deck.wt.setup_for_tests();
    (setup.wsl, setup.other_wsl) = if default == Env::Wsl { (launch, None) } else { (None, launch) };
    r.deck.wt = WtHost::new(setup, r.deck.wt.effects_for_tests(), Worker::inline(), clock);
    let (wsl, win) = (AgentEnv::Wsl(ubuntu()), AgentEnv::Windows);
    let (env, other) = if default == Env::Wsl { (wsl, win) } else { (win, wsl) };
    r.deck.env = env;
    r.deck.other = Some(other);
    r.wt_block("A", "Repos");
    r
}

fn folder(r: &Rig, name: &str) -> String {
    let p = r.deck.paths.app_dir.join("Repos").join(name);
    fs::create_dir_all(&p).unwrap();
    p.to_string_lossy().into_owned()
}

/// Wo das zuletzt geöffnete Fenster seinen Agenten startet.
fn last_env(r: &Rig) -> Env {
    let argv = r.launcher.0.lock().unwrap().last().cloned().expect("kein Start");
    if argv.iter().any(|a| a.ends_with("deck-wsl.exe")) { Env::Wsl } else { Env::Windows }
}

fn launches(r: &Rig) -> usize {
    r.launcher.0.lock().unwrap().len()
}

fn marks(r: &mut Rig, now: f64) -> Vec<(String, Option<Env>)> {
    let v = r.deck.tick(now);
    v.blocks.into_iter().flat_map(|b| b.tiles).map(|t| (t.slot, t.other_env)).collect()
}

#[test]
fn a_windows_session_opens_beside_the_wsl_ones_and_only_it_is_marked() {
    let mut r = both(Env::Wsl);
    let api = folder(&r, "api");
    r.deck.create_agent("A", 100.0);
    assert_eq!(last_env(&r), Env::Wsl, "das ＋ bleibt bei der eingestellten");
    r.deck.start_in(Env::Windows, &api, 101.0);
    assert_eq!(last_env(&r), Env::Windows);
    r.wt_agent("A1", 41);
    r.wt_agent("A2", 42);
    assert_eq!(marks(&mut r, 102.0), [("A1".into(), None), ("A2".into(), Some(Env::Windows))]);
}

#[test]
fn with_windows_as_default_the_wsl_session_is_the_marked_exception() {
    let mut r = both(Env::Windows);
    let api = folder(&r, "api");
    r.deck.create_agent("A", 100.0);
    assert_eq!(last_env(&r), Env::Windows);
    r.deck.start_in(Env::Wsl, &api, 101.0);
    assert_eq!(last_env(&r), Env::Wsl);
    let spec = r.last_spec();
    assert_eq!((spec["distro"].as_str(), spec["cwd"].as_str()), (Some("Ubuntu"), ubuntu().to_linux(&api).as_deref()));
    r.wt_agent("A1", 41);
    r.wt_agent("A2", 42);
    assert_eq!(marks(&mut r, 102.0), [("A1".into(), None), ("A2".into(), Some(Env::Wsl))]);
}

#[test]
fn a_folder_the_environment_cannot_open_starts_nothing() {
    let mut r = both(Env::Wsl);
    r.deck.start_in(Env::Windows, r"\\wsl.localhost\Ubuntu\home\dev\api", 100.0);
    assert_eq!(launches(&r), 0);
    r.deck.other = None;
    let api = folder(&r, "api");
    r.deck.start_in(Env::Windows, &api, 101.0);
    assert_eq!(launches(&r), 0, "ohne zweite Umgebung kein Start dort");
}

#[test]
fn a_recent_session_resumes_where_it_ran() {
    let mut r = both(Env::Wsl);
    let api = folder(&r, "api");
    r.deck.resume_session(Env::Windows, SID, &api, 100.0);
    assert_eq!(last_env(&r), Env::Windows);
    assert_eq!(r.last_claude_args(), ["--resume", SID]);
    let linux = ubuntu().to_linux(&api).unwrap();
    r.deck.resume_session(Env::Wsl, SID, &linux, 101.0);
    assert_eq!(last_env(&r), Env::Wsl);
}

#[test]
fn a_crashed_windows_agent_comes_back_under_windows() {
    let mut r = both(Env::Wsl);
    let api = folder(&r, "api");
    r.desk.set_input_idle(3600.0);
    r.deck.start_in(Env::Windows, &api, 5_000.0);
    r.wt_agent("A1", 41);
    r.state("A1", json!({"slot": "A1", "status": "running", "ts": 5_001.0, "session_id": SID, "cwd": api}));
    r.deck.tick(5_002.0);
    r.procs.alive.lock().unwrap().clear();
    r.deck.tick(5_003.0);
    r.deck.tick(5_004.0 + RESUME_DELAY_S);
    assert_eq!(launches(&r), 2);
    assert_eq!(last_env(&r), Env::Windows);
    assert!(r.last_claude_args().contains(&SID.to_string()));
}

#[test]
fn a_restarted_deck_still_knows_where_each_agent_runs_even_after_the_setting_changed() {
    let mut r = both(Env::Wsl);
    let api = folder(&r, "api");
    r.deck.create_agent("A", 100.0);
    r.deck.start_in(Env::Windows, &api, 101.0);
    let mut setup = r.deck.wt.setup_for_tests();
    setup.other_wsl = setup.wsl.take();
    let wt = WtHost::new(setup, r.deck.wt.effects_for_tests(), Worker::inline(), clock);
    assert_eq!((wt.default_env(), wt.env_of("A1"), wt.env_of("A2")), (Env::Windows, Env::Wsl, Env::Windows));
}

#[test]
fn after_a_reboot_each_chat_returns_to_its_own_environment() {
    use crate::tests_restore::{chat, write_snapshot};
    let mut r = both(Env::Wsl);
    let (mut a1, mut a2) = (chat("A1", "A", 0, "idle", 1, 4_000.0), chat("A2", "A", 1, "idle", 2, 4_000.0));
    a1["env"] = "wsl".into();
    a2["env"] = "windows".into();
    write_snapshot(&r, (1_000.0, 1_030.0), vec![a1, a2]);
    r.session.set(50_000.0, 50_030.0);
    r.deck.plan_restore(50_040.0);
    let mut seen = Vec::new();
    for i in 0..60 {
        let before = launches(&r);
        r.deck.tick(50_040.0 + f64::from(i));
        if launches(&r) > before {
            seen.push(last_env(&r));
            r.wt_agent(&format!("A{}", seen.len()), 60 + seen.len() as u32);
        }
    }
    assert_eq!(seen, [Env::Wsl, Env::Windows]);
}

/// Weitere Konten gibt es nur unter Windows: ein WSL-Agent zöge sonst auf das
/// Standardkonto um und ginge dabei neu auf.
#[test]
fn a_wsl_agent_stays_on_the_main_account_when_windows_agents_use_several() {
    let mut r = both(Env::Windows);
    let api = folder(&r, "api");
    r.deck.start_in(Env::Wsl, &api, 100.0);
    r.wt_agent("A1", 41);
    let entry = r.deck.store.slot_accounts.get("A1").expect("festgelegt");
    assert_eq!((entry.account.as_str(), entry.pin()), (deck_core::accounts::MAIN, Some(deck_core::accounts::MAIN)));
    assert!(r.deck.set_agent_account("A1", Some("a2")).is_err());
}

/// Eine Kopie für ein anderes Konto bekäme eine neue Session-ID, die es in WSL nicht gibt.
#[test]
fn a_wsl_session_resumes_as_itself_on_the_main_account_even_when_another_is_the_default() {
    let mut r = both(Env::Windows);
    let api = folder(&r, "api");
    r.deck.store.settings.insert("accounts".into(), json!([{"id": "a2", "label": "Zwei"}]));
    r.deck.store.settings.insert("default_account".into(), "a2".into());
    r.deck.resume_session(Env::Wsl, SID, &ubuntu().to_linux(&api).unwrap(), 100.0);
    assert_eq!(last_env(&r), Env::Wsl);
    assert_eq!(r.last_claude_args(), ["--resume", SID]);
    r.wt_agent("A1", 41);
    let entry = r.deck.store.slot_accounts.get("A1").expect("festgelegt");
    assert_eq!(entry.pin(), Some(deck_core::accounts::MAIN));
}

#[test]
fn agents_from_before_the_env_file_are_sorted_by_the_program_in_their_window() {
    let mut r = both(Env::Wsl);
    let proc = |pid, exe: &str| ProcessInfo { pid, parent_pid: 1, exe: exe.into(), start: None };
    r.wt_agent("A1", 41);
    r.wt_agent("A2", 42);
    assert_eq!(marks(&mut r, 100.0), [("A1".into(), None), ("A2".into(), None)], "Prozesse nicht lesbar: nichts raten");
    assert!(!r.deck.paths.app_dir.join("slot_env.json").exists());
    *r.procs.listed.lock().unwrap() = Some(vec![proc(41, "powershell.exe"), proc(42, "deck-wsl.exe")]);
    r.deck.wt = WtHost::new(r.deck.wt.setup_for_tests(), r.deck.wt.effects_for_tests(), Worker::inline(), clock);
    assert_eq!(marks(&mut r, 101.0), [("A1".into(), Some(Env::Windows)), ("A2".into(), None)]);
    let mut setup = r.deck.wt.setup_for_tests();
    setup.other_wsl = setup.wsl.take();
    *r.procs.listed.lock().unwrap() = None;
    r.deck.wt = WtHost::new(setup, r.deck.wt.effects_for_tests(), Worker::inline(), clock);
    assert_eq!((r.deck.wt.env_of("A1"), r.deck.wt.env_of("A2")), (Env::Windows, Env::Wsl), "gilt auch nach einem Wechsel der Einstellung");
}

/// Geöffnet, als WSL eingestellt war: ohne Eintrag gälte er als Agent auf dem Weg zum
/// Standardkonto.
#[test]
fn a_wsl_agent_from_before_the_switch_to_windows_is_pinned_and_never_moved() {
    let mut r = both(Env::Wsl);
    r.deck.create_agent("A", 5_000.0);
    crate::tests_accounts::agent(&r, "A1", 41, "idle");
    let mut setup = r.deck.wt.setup_for_tests();
    setup.other_wsl = setup.wsl.take();
    r.deck.wt = WtHost::new(setup, r.deck.wt.effects_for_tests(), Worker::inline(), clock);
    (r.deck.env, r.deck.other) = (AgentEnv::Windows, Some(AgentEnv::Wsl(ubuntu())));
    r.deck.store.set_slot_account("A1", None);
    let dir = r.deck.paths.app_dir.join("accounts").join("a2");
    deck_core::accounts::add(&mut r.deck.store.settings, "a2", "Zwei", &dir);
    deck_core::accounts::set_default(&mut r.deck.store.settings, "a2");
    r.accounts.sign_in_dir(&r.deck.paths.claude_dir(), "a@example.org");
    r.accounts.sign_in_dir(&dir, "b@example.org");
    let before = launches(&r);
    for i in 0..60 {
        r.deck.tick(5_002.0 + f64::from(i));
    }
    let entry = r.deck.store.slot_accounts.get("A1").expect("festgelegt");
    assert_eq!(entry.pin(), Some(deck_core::accounts::MAIN));
    assert_eq!(launches(&r), before, "kein Neustart");
}

#[test]
fn the_usage_of_wsl_agents_counts_only_where_wsl_is_the_default() {
    use deck_core::claude::usage_live::{WSL_LOGIN, Live, Window, write};
    for (default, seen) in [(Env::Windows, 10), (Env::Wsl, 98)] {
        let r = both(default);
        let live = |percent| Live { ts: 5_000.0, session: Some(Window { percent, resets_at: None }), week: None };
        write(&r.deck.paths.state_dir, deck_core::accounts::MAIN, live(10)).unwrap();
        write(&r.deck.paths.state_dir, WSL_LOGIN, live(98)).unwrap();
        let info = r.deck.account_info(&r.deck.account_list(), 5_001.0);
        assert_eq!(info[deck_core::accounts::MAIN].live.unwrap().session.unwrap().percent, seen);
    }
}

#[test]
fn with_windows_as_default_a_folder_in_a_distro_still_starts_like_the_plus() {
    let r = both(Env::Windows);
    let share = r"\\wsl.localhost\Debian\home\dev\api";
    assert!(r.deck.can_start(Env::Windows, share));
    assert!(!r.deck.can_start(Env::Wsl, share), "eine andere Distro erreicht Ubuntu nicht");
    let r = both(Env::Wsl);
    assert!(!r.deck.can_start(Env::Windows, share));
}

#[test]
fn a_new_agent_shows_the_start_mode_of_its_own_environment() {
    let mut r = both(Env::Wsl);
    let api = folder(&r, "api");
    let settings = |r: &Rig, name: &str, mode: &str| {
        let p = r.deck.paths.app_dir.join(name);
        fs::write(&p, json!({"permissions": {"defaultMode": mode}}).to_string()).unwrap();
        p
    };
    r.deck.paths.claude_settings = settings(&r, "wsl.json", "bypassPermissions");
    r.deck.create_agent("A", 100.0);
    r.deck.start_in(Env::Windows, &api, 101.0);
    r.wt_agent("A1", 41);
    r.wt_agent("A2", 42);
    let modes = |r: &mut Rig, now: f64| r.deck.tick(now).blocks.into_iter().flat_map(|b| b.tiles).map(|t| t.mode).collect::<Vec<_>>();
    let unknown = modes(&mut r, 102.0);
    assert!(!unknown[0].is_empty() && unknown[1].is_empty(), "nie der Modus der anderen Seite: {unknown:?}");
    r.deck.other_settings = Some(settings(&r, "windows.json", "plan"));
    let known = modes(&mut r, 103.0);
    assert_eq!(known[0], unknown[0]);
    assert!(!known[1].is_empty() && known[1] != known[0], "{known:?}");
}

#[test]
fn the_reopen_key_passes_over_a_wsl_chat_when_no_distro_is_set_up() {
    use crate::tests_restore::chat;
    let mut r = both(Env::Windows);
    let (mut a, mut b) = (chat("A1", "A", 0, "idle", 1, 4_000.0), chat("A2", "A", 1, "idle", 2, 4_000.0));
    (a["env"], b["env"]) = ("windows".into(), "wsl".into());
    (a["session_id"], b["session_id"]) = (SID.into(), SID2.into());
    let file = r.deck.paths.app_dir.join(deck_core::closed_chats::FILE);
    fs::write(&file, json!({"version": 1, "chats": [a, b]}).to_string()).unwrap();
    let mut setup = r.deck.wt.setup_for_tests();
    setup.other_wsl = None;
    r.deck.wt = WtHost::new(setup, r.deck.wt.effects_for_tests(), Worker::inline(), clock);
    r.wt_block("A", "Repos");
    r.deck.reopen_closed(5_000.0);
    assert_eq!((launches(&r), last_env(&r)), (1, Env::Windows));
    assert!(r.last_claude_args().contains(&SID.to_string()));
    assert!(fs::read_to_string(&file).unwrap().contains(SID2), "der WSL-Chat bleibt gemerkt");
}
