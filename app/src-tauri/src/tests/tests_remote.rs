//! Remote-Modus (`remote.rs`) gegen Attrappen: kein Test öffnet eine Verbindung.

use std::fs;
use std::sync::Arc;
use std::time::{Duration, Instant};

use deck_core::remote::host::Host;
use deck_core::remote::launch::{WindowSpec, decode};
use deck_core::remote::probe::Facts;
use deck_core::remote::view::RemoteLink;
use deck_core::remote::{DECK_ID, MODE, SERVERS};
use deck_core::restore::Env;
use deck_core::worktree_cleanup::Place;
use deck_services::remote::bundle::PROGRAMS;
use deck_services::remote::ssh::{Link, Output, Problem, Ssh};
use serde_json::json;

use crate::tests::{Rig, rig};
use crate::tests_restore::{NEW, OLD, T0, chat, sid, write_snapshot};

struct NoServer;

impl Ssh for NoServer {
    fn run(&self, _: &Host, _: &str, _: &[u8], _: Duration) -> Result<Output, String> {
        Err("kein Server".into())
    }
    fn open(&self, _: &Host, _: &str) -> Result<Link, String> {
        Err("kein Server".into())
    }
}

/// Ein Deck mit eingerichtetem Server `box`, Block A über dem Repos-Ordner.
fn with_server(mode: bool) -> Rig {
    let mut r = rig();
    let linux = r.deck.paths.exe_dir.join("linux");
    fs::create_dir_all(&linux).unwrap();
    for p in PROGRAMS {
        fs::write(linux.join(p), p).unwrap();
    }
    let s = &mut r.deck.store.settings;
    s.insert(SERVERS.into(), json!([{"host": "dev@box", "home": "/home/dev", "repos_root": "/home/dev/repos", "remote_control": true}]));
    s.insert(MODE.into(), mode.into());
    s.insert(DECK_ID.into(), "d1".into());
    r.deck.use_server(Arc::new(NoServer));
    r.wt_block("A", "Repos");
    r.deck.repos_root = Some("C:/Repos".into());
    r
}

fn argv(r: &Rig) -> Vec<String> {
    r.launcher.0.lock().unwrap().last().cloned().expect("kein Start")
}

fn on_server(r: &Rig) -> bool {
    argv(r).iter().any(|a| a.ends_with("deck-remote.exe"))
}

fn window(r: &Rig) -> WindowSpec {
    decode(argv(r).last().unwrap()).expect("Startangaben")
}

fn launches(r: &Rig) -> usize {
    r.launcher.0.lock().unwrap().len()
}

#[test]
fn the_switch_decides_where_new_agents_start_and_running_ones_stay() {
    let mut r = with_server(false);
    r.deck.put("model", json!("opus[1m]"));
    r.deck.create_agent("A", 100.0);
    assert!(!on_server(&r), "ohne Remote-Modus ändert ein Server nichts");
    r.wt_agent("A1", 41);

    r.deck.set_remote_mode(true).unwrap();
    r.deck.create_agent("A", 101.0);
    let w = window(&r);
    assert_eq!((w.host.as_str(), w.slot.as_str(), w.server.cwd.as_str()), ("dev@box", "A2", "/home/dev/repos"));
    assert_eq!(w.server.args, ["--model", "opus[1m]"]);
    assert_eq!(w.server.remote_control, "repos A2");
    r.wt_agent("A2", 42);
    let marks: Vec<_> = r.deck.tick(102.0).blocks.into_iter().flat_map(|b| b.tiles).map(|t| (t.slot, t.other_env)).collect();
    assert_eq!(marks, [("A1".into(), None), ("A2".into(), Some(Env::Remote))]);

    assert_eq!(r.deck.tick(102.5).blocks[0].tiles[1].folder, None, "der Repos-Ordner dort ist kein fremder");

    r.deck.set_remote_mode(false).unwrap();
    r.deck.create_agent("A", 103.0);
    assert!(!on_server(&r));
    assert_eq!(r.deck.wt.env_of("A2"), Env::Remote);
}

#[test]
fn a_local_agent_in_a_slot_keeps_the_session_still_running_there_off_its_tile() {
    let mut r = with_server(false);
    let hub = r.deck.remote.hub.clone().unwrap();
    let old = hub.open("A1", Some("s1"), None);
    r.deck.create_agent("A", 100.0);
    assert!(argv(&r).iter().any(|a| a == "A1") && !on_server(&r));
    let slots = hub.slots();
    assert_eq!(slots.slot_of(&old), None);
    assert!(slots.sessions.contains_key(&old) && slots.kills.is_empty(), "sie arbeitet dort weiter");
}

#[test]
fn a_block_over_a_repo_starts_in_the_same_repo_on_the_server() {
    let mut r = with_server(true);
    r.wt_block("B", "api");
    let remote = r.deck.remote.env.clone().unwrap();
    let there = remote.remote().unwrap().to_windows("/home/dev/repos/api");
    r.deck.create_agent("B", 100.0);
    assert_eq!(window(&r).server.cwd, "/home/dev/repos", "das Repo gibt es dort nicht");
    fs::create_dir_all(std::path::Path::new(&there).join(".git")).unwrap();
    r.deck.create_agent("B", 101.0);
    assert_eq!(window(&r).server.cwd, "/home/dev/repos/api");
}

#[test]
fn closing_the_tile_ends_the_session_there_and_a_closed_window_only_after_a_while() {
    let mut r = with_server(true);
    for i in 0..2 {
        r.deck.create_agent("A", 100.0 + f64::from(i));
        let slot = format!("A{}", i + 1);
        r.wt_agent(&slot, 41 + i as u32);
    }
    r.deck.tick(102.0);
    let hub = r.deck.remote.hub.clone().unwrap();
    let name = |s: &str| hub.slots().name_of(s).map(String::from);
    let (a1, a2) = (name("A1").unwrap(), name("A2").unwrap());
    r.deck.close_agent("A1");
    assert!(hub.slots().kills.contains(&a1));

    r.desk.set_input_idle(1.0);
    r.procs.alive.lock().unwrap().clear();
    r.deck.tick(110.0);
    assert!(!hub.slots().kills.contains(&a2) && name("A2").is_none(), "erst Frist");
    r.deck.tick(120.0);
    assert!(!hub.slots().kills.contains(&a2));
    r.deck.tick(171.0);
    assert!(hub.slots().kills.contains(&a2));
}

#[test]
fn a_shutdown_of_the_laptop_never_ends_an_agent_on_the_server() {
    let mut r = with_server(true);
    r.deck.create_agent("A", 100.0);
    r.wt_agent("A1", 41);
    r.deck.tick(101.0);
    r.desk.set_input_idle(1.0);
    r.procs.alive.lock().unwrap().clear();
    r.deck.tick(110.0);
    r.deck.restore.ending.store(crate::restore::ENDING, std::sync::atomic::Ordering::SeqCst);
    r.deck.tick(111.0);
    r.deck.tick(300.0);
    assert!(r.deck.remote.hub.as_ref().unwrap().slots().kills.is_empty());
}

#[test]
fn after_a_reboot_of_the_laptop_the_window_finds_its_running_session_again() {
    let mut r = with_server(true);
    let hub = r.deck.remote.hub.clone().unwrap();
    let running = hub.open("A1", Some(&sid(1)), None);
    let fresh = hub.open("A2", None, None);
    let (mut a1, mut a2) = (chat("A1", "A", 0, "running", 1, 4_000.0), chat("A2", "A", 1, "idle", 2, 4_000.0));
    let mirror = r.deck.remote.env.as_ref().unwrap().remote().unwrap().to_windows("/home/dev/repos/api");
    for c in [&mut a1, &mut a2] {
        (c["env"], c["cwd"]) = ("remote".into(), mirror.clone().into());
    }
    a2["session_id"] = "".into();
    write_snapshot(&r, OLD, vec![a1, a2]);
    r.session.set(NEW.0, NEW.1);
    r.deck.plan_restore(T0);
    let mut seen = Vec::new();
    for i in 0..60 {
        let before = launches(&r);
        r.deck.tick(T0 + f64::from(i));
        if launches(&r) > before {
            let w = window(&r);
            seen.push((w.server.name.clone(), w.server.cwd.clone()));
            r.wt_agent(&w.slot, 60 + seen.len() as u32);
        }
    }
    assert_eq!(seen, [(running, "/home/dev/repos/api".to_string()), (fresh, "/home/dev/repos/api".to_string())]);
}

#[test]
fn an_unreachable_server_is_said_and_never_replaced_silently() {
    let mut r = with_server(true);
    assert!(!r.deck.remote_offline(), "vor dem ersten Versuch gilt er nicht als weg");
    let hub = r.deck.remote.hub.clone().unwrap();
    r.deck.create_agent("A", 100.0);
    r.wt_agent("A1", 41);
    hub.start();
    let until = Instant::now() + Duration::from_secs(10);
    while !r.deck.remote_offline() {
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(5));
    }
    let v = r.deck.tick(101.0);
    assert_eq!(v.blocks[0].tiles[0].status_label, "Server getrennt");
    assert_eq!(r.deck.remote_view().link, RemoteLink::Unreachable);
    r.deck.create_local("A", 102.0);
    assert!(!on_server(&r), "auf Wunsch auf dem Laptop");
    hub.stop();
}

fn good() -> Facts {
    Facts {
        os: "Linux".into(), arch: "x86_64".into(), home: "/home/me".into(), tmux: true, git: true, curl: true, tar: true, bash: true, linger: true,
        repos: "/home/me/Repos".into(), claude: "2.1.325".into(), remote_control: true, ..Default::default()
    }
}

#[test]
fn a_server_counts_as_set_up_once_everything_is_there_and_is_not_left_with_agents_on_it() {
    let mut r = rig();
    r.deck.use_server(Arc::new(NoServer));
    assert!(r.deck.set_remote_mode(true).is_err(), "ohne Server kein Schalter");
    assert!(r.deck.begin_remote_check("-oProxyCommand=x").is_err());
    let host = r.deck.begin_remote_check("me@box").unwrap();
    r.deck.finish_remote_check(&host, Err((Problem::Access, "ssh Exit 255".into())));
    assert!(!r.deck.remote_view().configured && r.deck.remote_view().checks[0].action.is_some());
    r.deck.finish_remote_check(&host, Ok(Facts { claude: String::new(), ..good() }));
    assert!(!r.deck.remote_view().configured);
    r.deck.finish_remote_check(&host, Ok(good()));
    let v = r.deck.remote_view();
    assert_eq!((v.configured, v.mode, v.host.as_str(), v.repos_root.as_str()), (true, false, "me@box", "/home/me/Repos"));

    r.deck.set_remote_mode(true).unwrap();
    r.deck.remote.hub.as_ref().unwrap().open("A1", None, None);
    assert!(r.deck.begin_remote_check("other").is_err() && r.deck.remove_remote().is_err());
    assert!(r.deck.begin_remote_check("me@box").is_ok(), "denselben prüfen geht immer");

    let hub = r.deck.remote.hub.clone().unwrap();
    hub.close("A1");
    let lone = hub.open("A1", Some("s1"), None);
    hub.detach("A1");
    assert_eq!(r.deck.leave_server(), Ok(false), "ohne Verbindung wartet das Entfernen nicht");
    assert!(hub.slots().kills.contains(&lone));
    assert!(r.deck.remove_remote().is_ok() && !r.deck.remote_view().configured);
}

#[test]
fn a_freed_slot_leaves_its_worktree_on_the_server_to_the_cleanup_there() {
    let mut r = with_server(true);
    r.deck.create_agent("A", 100.0);
    r.wt_agent("A1", 41);
    let remote = r.deck.remote.env.clone().unwrap();
    let there = remote.remote().unwrap().to_windows("/home/dev/repos/api.wt/demo-1");
    fs::write(r.deck.paths.state_dir.join("A1.worktree"), "/home/dev/repos/api.wt/demo-1").unwrap();
    r.deck.tick(101.0);
    r.deck.cleanup_worktrees("A1");
    let place = Place::Server { host: "dev@box".into(), dir: "/home/dev/repos/api.wt/demo-1".into() };
    assert_eq!(*r.deck.services.remembered.lock().unwrap(), [(there.clone(), place)]);

    // Ohne Server liefe git sonst auf dem Laptop, im Spiegel.
    r.deck.remote.env = None;
    r.deck.worktrees.insert("A1".into(), there);
    r.deck.cleanup_worktrees("A1");
    assert_eq!(r.deck.services.remembered.lock().unwrap().len(), 1);
}

#[test]
fn the_picture_key_only_knows_windows_of_the_server() {
    let mut r = with_server(false);
    r.deck.create_agent("A", 100.0);
    r.wt_agent("A1", 41);
    r.deck.set_remote_mode(true).unwrap();
    r.deck.create_agent("A", 101.0);
    r.wt_agent("A2", 42);
    r.deck.tick(102.0);
    r.deck.tick(103.0);
    assert_eq!(r.deck.remote.windows.read().unwrap().iter().collect::<Vec<_>>(), ["A2"]);
}

#[test]
fn orders_from_the_server_are_taken_as_soon_as_the_repos_folder_is_known() {
    let mut r = with_server(true);
    let repos = tempfile::tempdir().unwrap();
    r.deck.repos_root = None;
    r.deck.apply_remote();
    let hub = r.deck.remote.hub.clone().unwrap();
    assert!(!hub.takes_guests());
    r.deck.put("repos_root", json!(repos.path().to_string_lossy()));
    r.deck.ensure_home_terminal();
    assert!(hub.takes_guests());
    r.deck.remove_remote().unwrap();
    assert!(!hub.takes_guests());
}
