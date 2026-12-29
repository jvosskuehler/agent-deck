//! Mehrere Konten auf dem Server (`server_accounts.rs`).

use std::fs;
use std::time::Duration;

use deck_core::account_settle::SETTLE_S;
use deck_core::accounts::MAIN;
use deck_core::remote::accounts::{LoginCall, LoginState, ServerAccount};
use deck_core::remote::host::Host;
use deck_core::remote::launch::decode;
use deck_core::remote::probe::RemoteAction;
use deck_core::remote::proto::{Live, ToDeck};
use deck_core::restore::Env;
use deck_services::remote::hub::Hub;
use serde_json::json;

use crate::tests_accounts::{agent, entry, full, killed, launches, tile};
use crate::tests_server_world::*;

#[test]
fn the_server_gets_the_accounts_of_the_laptop_and_a_new_one_follows_by_itself() {
    let mut w = World::new(ALL);
    let ids = |h: &Hub| h.accounts().iter().map(|a: &ServerAccount| (a.id.clone(), a.owner.as_ref().unwrap().account.clone())).collect::<Vec<_>>();
    let of = |v: &[(&str, &str)]| v.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect::<Vec<_>>();
    assert_eq!(ids(&w.hub), of(&[(MAIN, "a"), ("a2", "b"), ("a3", "c")]));
    w.r.deck.remove_account("a3").unwrap();
    w.r.deck.tick(T0);
    assert_eq!(ids(&w.hub), of(&[(MAIN, "a"), ("a2", "b")]));
    let view = w.r.deck.remote_view();
    assert_eq!(view.accounts.iter().map(|a| (a.label.as_str(), a.state)).collect::<Vec<_>>(), [("Konto 1", Some(LoginState::SignedIn)), ("Privat", Some(LoginState::SignedIn))]);
}

#[test]
fn with_one_account_the_server_keeps_whoever_is_signed_in_there() {
    let mut w = World::new(ALL);
    w.r.deck.remove_account("a3").unwrap();
    w.r.deck.remove_account("a2").unwrap();
    w.r.deck.tick(T0);
    let only = w.hub.accounts();
    assert_eq!((only.len(), only[0].only, only[0].mail.is_none()), (1, true, true));
}

#[test]
fn the_new_default_moves_an_agent_on_the_server_once_and_with_its_talk_and_model() {
    let mut w = World::new(ALL);
    let first = w.agent();
    assert_eq!((id(&first), first.renew), (MAIN, 0));
    assert_eq!(first.account.as_ref().unwrap().mail, None, "die Angaben stehen in der Prozessliste des Servers");

    w.r.deck.set_default_account("a2").unwrap();
    w.settle(T0 + 1.0);
    assert_eq!(killed(&w.r), [40]);
    let next = w.spec();
    assert_eq!((next.name.as_str(), id(&next)), (first.name.as_str(), "a2"), "dieselbe Sitzung dort");
    assert!(next.renew > 0);
    assert_eq!(&next.args[..2], ["--resume", SID], "die Kopie legt der Server an");
    assert!(next.args.windows(2).any(|a| a == ["--effort", "high"]), "{:?}", next.args);

    // Bis der Server bestätigt, meldet er das alte Konto: kein zweiter Umzug, kein Zurück.
    w.new_window(41, T0 + 5.0);
    for i in 0..30 {
        w.r.deck.tick(T0 + 7.0 + f64::from(i));
    }
    assert_eq!((launches(&w.r).len(), w.entry()), (2, Some(entry("a2", false, None))));
    w.runs("B1", Some("a2"));
    let v = w.r.deck.tick(T0 + 40.0);
    let a = tile(&v, "B1").account.unwrap();
    assert_eq!((a.id.as_str(), a.moving_to), ("a2", None));
    assert_eq!(w.hub.renewal(&next.name), 0, "ein späterer Agent in diesem Slot bekommt eine eigene Sitzung");
}

#[test]
fn an_agent_without_a_talk_yet_moves_within_its_session_there() {
    let mut w = World::new(ALL);
    w.r.deck.create_agent("B", T0 - 15.0);
    let first = w.spec();
    agent(&w.r, "B1", 40, "idle");
    w.r.state("B1", json!({"slot": "B1", "status": "idle", "ts": T0 - 10.0}));
    let name = first.name.clone();
    w.say(ToDeck::Live { sessions: vec![Live { name: name.clone(), session_id: String::new(), account: Some(MAIN.into()) }] });
    until("läuft", || w.hub.runs_as("B1").is_some());
    w.r.deck.tick(T0);
    std::thread::sleep(Duration::from_millis(5));
    w.r.deck.set_default_account("a2").unwrap();
    w.settle(T0 + 1.0);
    let next = w.spec();
    assert_eq!((next.name, next.renew > 0), (name, true), "sonst liefe das alte claude ohne Fenster weiter");
}

#[test]
fn a_move_waits_until_the_server_can_be_reached() {
    let mut w = World::new(ALL);
    w.agent();
    w.disconnect();
    w.r.deck.set_default_account("a2").unwrap();
    w.settle(T0 + 1.0);
    w.settle(T0 + 30.0);
    assert!(w.r.deck.move_agent_now("B1", T0 + 60.0).unwrap_err().contains("nicht erreichbar"));
    assert_eq!(launches(&w.r).len(), 1);
    w.hub.retry_now();
    w.connect();
    w.settle(T0 + 90.0);
    assert_eq!(id(&w.spec()), "a2");
}

#[test]
fn the_title_of_the_talk_goes_along_when_the_server_goes_on_with_a_copy() {
    let mut w = World::new(ALL);
    w.agent();
    let dir = deck_core::claude::summary_cache::summary_dir(&w.r.deck.paths.state_dir);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join(format!("{SID}.json")), "{}").unwrap();
    w.r.deck.set_default_account("a2").unwrap();
    w.settle(T0 + 1.0);
    w.new_window(41, T0 + 5.0);
    w.runs("B1", Some("a2"));
    w.r.deck.tick(T0 + 8.0);
    let copy = "11111111-c282-46f1-afa7-97d71d17b0b9";
    w.r.state("B1", json!({"slot": "B1", "status": "idle", "ts": T0 + 9.0, "session_id": copy}));
    w.r.deck.tick(T0 + 10.0);
    assert!(dir.join(format!("{copy}.json")).exists());
}

#[test]
fn a_second_try_for_the_window_asks_for_the_same_restart() {
    let mut w = World::new(ALL);
    w.agent();
    w.r.deck.set_default_account("a2").unwrap();
    w.settle(T0 + 1.0);
    let first = w.spec();
    w.r.procs.alive.lock().unwrap().clear();
    w.r.deck.tick(T0 + 4.0);
    w.r.deck.tick(T0 + 4.0 + deck_core::crash_resume::LAUNCH_WAIT_S);
    assert_eq!(launches(&w.r).len(), 3);
    let second = w.spec();
    assert_eq!((&second.slot, &second.name), (&first.slot, &first.name));
    assert_eq!((second.renew, id(&second)), (first.renew, "a2"), "gleiche Zahl: der Server startet nur einmal neu");
}

#[test]
fn right_after_a_switch_the_target_is_still_the_one_that_fits_the_server() {
    use LoginState::{Expired, SignedIn};
    let mut w = World::new([SignedIn, SignedIn, Expired]);
    w.agent();
    w.r.deck.set_default_account("a2").unwrap();
    w.settle(T0 + 1.0);
    w.r.deck.set_default_account("a3").unwrap();
    w.r.procs.alive.lock().unwrap().clear();
    w.r.deck.tick(T0 + 4.0);
    w.new_window(41, T0 + 5.0);
    assert!(w.r.deck.acc.waits.reason("B1").is_none(), "Konto 3 ist dort abgelaufen und kein Ziel");
    assert_eq!((launches(&w.r).len(), w.entry().unwrap().account), (2, "a2".to_string()));
}

#[test]
fn a_window_that_comes_late_still_gets_its_time_to_be_confirmed() {
    let mut w = World::new(ALL);
    w.agent();
    w.r.deck.set_default_account("a2").unwrap();
    w.settle(T0 + 1.0);
    w.r.procs.alive.lock().unwrap().clear();
    let wait = deck_core::crash_resume::LAUNCH_WAIT_S;
    for t in [4.0, 4.0 + wait, 50.0 + wait] {
        w.r.deck.tick(T0 + t);
    }
    w.new_window(41, T0 + 51.0 + wait);
    w.r.deck.tick(T0 + 54.0 + wait);
    assert_eq!((launches(&w.r).len(), w.entry().unwrap().account), (3, "a2".to_string()), "der Server meldet noch das alte Konto");
}

#[test]
fn a_move_the_server_never_confirms_is_not_repeated_at_once() {
    let mut w = World::new(ALL);
    w.agent();
    w.r.deck.set_default_account("a2").unwrap();
    w.settle(T0 + 1.0);
    w.new_window(41, T0 + 5.0);
    for i in 0..300 {
        w.r.deck.tick(T0 + 7.0 + f64::from(i));
    }
    assert_eq!(launches(&w.r).len(), 2, "der Server meldet weiter das alte Konto");
    w.settle(T0 + 7.0 + 90.0 + crate::server_accounts::RETRY_UNCONFIRMED_S + 5.0);
    assert_eq!(launches(&w.r).len(), 3, "nach der Pause ein neuer Versuch");
}

#[test]
fn a_new_agent_in_the_slot_inherits_no_open_switch() {
    let mut w = World::new(ALL);
    w.agent();
    w.r.deck.set_default_account("a2").unwrap();
    w.settle(T0 + 1.0);
    assert!(w.r.deck.acc.unconfirmed.contains_key("B1"));
    w.r.deck.forget_account_traces("B1");
    assert!(w.r.deck.acc.unconfirmed.is_empty());
}

#[test]
fn an_account_not_signed_in_there_is_no_target_and_the_agent_stays() {
    use LoginState::{Expired, Missing, SignedIn};
    let mut w = World::new([SignedIn, Missing, Expired]);
    w.agent();
    w.r.deck.set_default_account("a2").unwrap();
    for i in 0..10 {
        w.r.deck.tick(T0 + 1.0 + f64::from(i));
    }
    assert_eq!(launches(&w.r).len(), 1);
    assert_eq!(tile(&w.r.deck.tick(T0 + 12.0), "B1").account.unwrap().moving_to, None);
    for a in ["a2", "a3"] {
        let e = w.r.deck.set_agent_account("B1", Some(a)).unwrap_err();
        assert!(e.contains("auf dem Server nicht angemeldet"), "{e}");
    }
    w.r.deck.create_agent("B", T0 + 13.0);
    assert_eq!(id(&w.spec()), MAIN, "auch ein neuer Agent startet dort, wo angemeldet ist");

    w.logins(ALL);
    w.settle(T0 + 20.0);
    assert_eq!(id(&w.spec()), "a2", "nach der Anmeldung zieht er nach");
}

#[test]
fn a_pin_holds_on_the_server_against_the_default() {
    let mut w = World::new(ALL);
    w.agent();
    assert_eq!(w.r.deck.account_menu("B1").len(), 4);
    w.r.deck.set_agent_account("B1", Some("a3")).unwrap();
    w.settle(T0 + 1.0);
    assert_eq!(id(&w.spec()), "a3");
    w.new_window(41, T0 + 5.0);
    w.runs("B1", Some("a3"));
    w.r.deck.set_default_account("a2").unwrap();
    w.settle(T0 + 10.0);
    w.settle(T0 + 20.0);
    assert_eq!((launches(&w.r).len(), w.entry()), (2, Some(entry("a3", true, None))));
}

#[test]
fn at_the_limit_the_agent_on_the_server_moves_with_the_default() {
    let mut w = World::new(ALL);
    w.agent();
    let snaps = [(MAIN, 99), ("a2", 10), ("a3", 50)];
    for (id, percent) in snaps {
        w.r.deck.services.test_usage.insert(id.into(), full(percent));
    }
    w.settle(T0 + 1.0);
    w.settle(T0 + 5.0);
    assert_eq!(id(&w.spec()), "a2");
}

#[test]
fn a_sign_in_that_ran_out_there_moves_the_agent_to_one_that_works() {
    use LoginState::{Expired, SignedIn};
    let mut w = World::new(ALL);
    w.agent();
    w.logins([Expired, SignedIn, SignedIn]);
    let v = w.r.deck.tick(T0 + 1.0);
    assert_ne!(tile(&v, "B1").status_label, "idle");
    w.r.deck.tick(T0 + 1.0 + SETTLE_S);
    assert_ne!(id(&w.spec()), MAIN);
}

#[test]
fn without_a_connection_nothing_moves_and_afterwards_the_server_has_the_last_word() {
    let mut w = World::new(ALL);
    w.agent();
    w.r.deck.set_default_account("a2").unwrap();
    w.settle(T0 + 1.0);
    w.new_window(41, T0 + 5.0);
    // Netz weg, bevor der Server den Umzug bestätigen konnte.
    w.disconnect();
    for i in 0..20 {
        w.r.deck.tick(T0 + 10.0 + 20.0 * f64::from(i));
    }
    assert_eq!((launches(&w.r).len(), w.entry().unwrap().account), (2, "a2".to_string()));
    w.hub.retry_now();
    w.connect();
    w.runs("B1", Some(MAIN));
    w.r.deck.tick(T0 + 400.0);
    assert_eq!(w.entry().unwrap().account, "a2", "das Fenster braucht einen Moment länger");
    w.runs("B1", Some("a3"));
    w.r.deck.tick(T0 + 600.0);
    assert_eq!(w.entry().unwrap().account, "a3", "danach gilt, was der Server meldet");
}

#[test]
fn agents_from_the_time_of_one_account_there_are_freed_once_and_shown_under_the_real_one() {
    let mut w = World::new(ALL);
    w.agent();
    w.r.deck.store.settings.remove("server_accounts");
    w.r.deck.store.set_slot_account("B1", Some(entry(MAIN, true, None)));
    w.runs("B1", Some("a3"));
    w.r.deck.store.settings.insert("default_account".into(), "a3".into());
    let v = w.r.deck.tick(T0 + 1.0);
    let a = tile(&v, "B1").account.unwrap();
    assert_eq!((a.id.as_str(), a.pinned, a.moving_to), ("a3", false, None));
    assert_eq!(launches(&w.r).len(), 1, "kein Neustart nur wegen des Updates");

    w.r.deck.set_agent_account("B1", Some("a3")).unwrap();
    w.r.deck.tick(T0 + 2.0);
    assert_eq!(w.entry(), Some(entry("a3", true, None)), "eine Wahl des Nutzers bleibt");
}

#[test]
fn an_agent_under_an_account_this_laptop_does_not_know_is_left_alone() {
    let mut w = World::new(ALL);
    w.agent();
    w.runs("B1", None);
    w.r.deck.set_default_account("a2").unwrap();
    w.settle(T0 + 1.0);
    w.settle(T0 + 5.0);
    assert_eq!(launches(&w.r).len(), 1);
}

#[test]
fn the_sign_in_window_gets_every_account() {
    let mut w = World::new(ALL);
    let done = w.r.deck.paths.app_dir.join("x.done");
    let line = w.r.deck.remote_step_line(RemoteAction::Login, &Host::parse("dev@box").unwrap(), &done);
    let call: LoginCall = line.iter().find_map(|a| decode(a.strip_prefix("--spec=")?)).expect("Auftrag");
    assert_eq!((call.login.deck.as_str(), call.login.accounts.len()), ("d1", 3));
    assert_eq!((call.login.accounts[1].id.as_str(), &call.login.accounts[1].mail), ("a2", &None), "die Angaben stehen in der Prozessliste des Servers");
    assert!(call.program.ends_with("/deck-server") && !call.login.run.is_empty());
    assert_eq!(w.r.deck.wt.env_of("B1"), Env::Windows);
}

#[test]
fn a_chat_on_the_server_shows_the_workers_it_started_there() {
    use deck_core::remote::proto::ServerWorker;
    use deck_core::view::Status;
    use deck_core::worker::record::{Owner, Phase};
    let mut w = World::new(ALL);
    let name = w.agent().name;
    w.r.state("B1", json!({"slot": "B1", "status": "idle", "ts": T0, "session_id": SID}));
    assert_eq!(tile(&w.r.deck.tick(T0 + 1.0), "B1").status, Status::Idle);
    let worker = |n: &str, session: Option<&str>, shell: Option<&str>| ServerWorker { name: n.into(), phase: Phase::Running, owner: Owner { session: session.map(String::from), shell: shell.map(String::from) } };
    // Nach `/clear` oder einem Kontowechsel passt nur noch der Name der Sitzung.
    w.say(ToDeck::Workers { all: vec![worker("w1", Some(SID), None), worker("w2", Some("frueher"), Some(&name)), worker("w3", Some("fremd"), Some("d1-A1-1"))] });
    until("Arbeiter", || w.hub.workers().len() == 3);
    let t = tile(&w.r.deck.tick(T0 + 2.0), "B1");
    assert_eq!((t.status, t.status_label.as_str()), (Status::Thinking, "2 Arbeiter"));
    w.say(ToDeck::Workers { all: vec![] });
    until("fertig", || w.hub.workers().is_empty());
    assert_eq!(tile(&w.r.deck.tick(T0 + 3.0), "B1").status, Status::Idle);
}
