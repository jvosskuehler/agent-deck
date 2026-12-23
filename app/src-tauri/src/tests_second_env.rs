//! Agenten in beiden Umgebungen nebeneinander (`second_env.rs`, `wt_env.rs`) gegen
//! Attrappen: eingestellt ist WSL, einzelne laufen unter Windows, und umgekehrt.

use std::fs;

use deck_core::crash_resume::RESUME_DELAY_S;
use deck_core::restore::Env;
use deck_core::wsl::{AgentEnv, Wsl};
use serde_json::json;

use crate::tests::{Rig, clock, rig};
use crate::worker::Worker;
use crate::wt_host::WtHost;
use crate::wt_setup::WslLaunch;

const SID: &str = "f9cc922b-c282-46f1-afa7-97d71d17b0b9";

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
