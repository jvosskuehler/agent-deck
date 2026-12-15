//! Chats nach einem Neustart des Rechners wiederherstellen (`restore.rs`) gegen Attrappen:
//! kein Test öffnet ein echtes Fenster oder fragt die echte Sitzung von Windows.

use std::sync::atomic::Ordering;

use deck_core::crash_resume::RESUME_DELAY_S;
use deck_core::restore::{CLOSE_GRACE_S, FILE};
use deck_core::restore_plan::{GAP_S, LANDED_CHECK_S, START_DELAY_S};
use deck_core::standby::{self, Parked, Side};
use deck_win::procs::ProcessInfo;
use deck_win::{Hwnd, Rect};
use serde_json::{Value, json};

use crate::restore::{ENDING, Restore};
use crate::tests::{Rig, rig};
use crate::tests_accounts::{dir_of, entry, launches, shell_at, three_accounts, tile};

/// Die Sitzung vor dem Neustart und die danach (Unix-Sekunden).
pub(crate) const OLD: (f64, f64) = (1_000.0, 1_030.0);
pub(crate) const NEW: (f64, f64) = (90_000.0, 90_030.0);
pub(crate) const T0: f64 = 100_000.0;

pub(crate) fn sid(n: u32) -> String {
    format!("f9cc922b-c282-46f1-afa7-97d71d17b0{n:02}")
}

pub(crate) fn filetime(unix: f64) -> i64 {
    ((unix + 11_644_473_600.0) * 1e7) as i64
}

/// Ein Chat im Abbild, dessen Shell zur Unix-Zeit `start` aufging.
pub(crate) fn chat(slot: &str, block: &str, pos: usize, status: &str, n: u32, start: f64) -> Value {
    json!({"slot": slot, "session_id": sid(n), "block": block, "pos": pos, "status": status, "env": "windows",
        "effort": "high", "shell": {"pid": 700 + n, "created": filetime(start)}})
}

pub(crate) fn write_snapshot(r: &Rig, session: (f64, f64), chats: Vec<Value>) {
    let snap = json!({"version": 1, "session": {"boot": session.0, "logon": session.1}, "chats": chats});
    std::fs::write(r.deck.paths.app_dir.join(FILE), snap.to_string()).unwrap();
}

pub(crate) fn snapshot(r: &Rig) -> Value {
    deck_core::paths::load_json(&r.deck.paths.app_dir.join(FILE)).unwrap_or(Value::Null)
}

pub(crate) fn slots_in_snapshot(r: &Rig) -> Vec<String> {
    snapshot(r)["chats"].as_array().map(|a| a.iter().filter_map(|c| c["slot"].as_str().map(String::from)).collect()).unwrap_or_default()
}

/// Die Shell eines Slots aus der Zeit vor dem Neustart: ihre Marke liegt noch da, der
/// Prozess ist weg.
pub(crate) fn dead_shell(r: &Rig, slot: &str, pid: u32, start: f64) {
    let rec = json!({"pid": pid, "created": filetime(start), "slot": slot});
    std::fs::write(r.deck.paths.state_dir.join(format!("{slot}.wtpid")), rec.to_string()).unwrap();
}

/// Das Deck geht nach einem Neustart von Windows wieder auf: alle Shells tot, eine neue
/// Sitzung (nach `T0`), ein frisches Wiederherstellen.
pub(crate) fn reboot(r: &mut Rig) {
    r.procs.alive.lock().unwrap().clear();
    r.session.set(T0 + 100.0, T0 + 130.0);
    r.deck.restore = Restore::default();
    r.deck.restore.session = r.session.clone();
    // Ein neuer Prozess: nichts aus dem alten wartet noch aufs Fortsetzen.
    r.deck.resumes.clear();
}

pub(crate) fn window_names(r: &Rig) -> Vec<String> {
    launches(r).iter().filter_map(|argv| argv.iter().find_map(|a| a.strip_prefix("deck-").map(String::from))).collect()
}

/// Block B (mit drei Konten) und Block C, im Abbild drei Chats aus der alten Sitzung.
pub(crate) fn three_chats_before_a_restart() -> Rig {
    let mut r = three_accounts();
    r.wt_block("C", "Other");
    let mut b1 = chat("B1", "B", 0, "running", 1, OLD.1 + 60.0);
    b1["account"] = serde_json::to_value(entry("a2", true, None)).unwrap();
    b1["cwd"] = json!(r.deck.paths.app_dir.to_string_lossy());
    write_snapshot(&r, OLD, vec![chat("C2", "C", 0, "done", 3, OLD.1 + 90.0), chat("B3", "B", 1, "idle", 2, OLD.1 + 70.0), b1]);
    for (slot, pid) in [("B1", 701), ("B3", 702), ("C2", 703)] {
        dead_shell(&r, slot, pid, OLD.1 + 60.0);
    }
    r.session.set(NEW.0, NEW.1);
    r.desk.set_input_idle(3600.0);
    r
}

#[test]
fn after_a_restart_every_chat_comes_back_in_its_block_and_order_one_after_another() {
    let mut r = three_chats_before_a_restart();
    r.deck.tick(T0);
    assert!(launches(&r).is_empty(), "erst nach der Anlaufzeit");
    let mut t = T0 + START_DELAY_S;
    r.deck.tick(t);
    assert_eq!(window_names(&r), ["B1"], "einer nach dem anderen");
    let spec = r.last_spec();
    assert_eq!(spec["config_dir"], json!(dir_of(&r, "a2").to_string_lossy()), "unter seinem Konto");
    let argv = launches(&r)[0].clone();
    assert!(argv.iter().any(|a| *a == r.deck.paths.app_dir.to_string_lossy()), "in seinem Arbeitsordner: {argv:?}");
    let args = r.last_claude_args();
    assert_eq!(&args[..2], ["--resume", sid(1).as_str()]);
    assert!(args.last().unwrap().contains("neu gestartet"), "mitten in der Arbeit: mit Anstoß {args:?}");

    for (slot, pid, n) in [("B1", 801, 1), ("B3", 802, 2)] {
        r.wt_agent(slot, pid);
        t += 1.0;
        r.deck.tick(t);
        assert_eq!(launches(&r).len(), n, "erst nach der Pause der nächste");
        t += GAP_S;
        r.deck.tick(t);
    }
    assert_eq!(window_names(&r), ["B1", "B3", "C2"]);
    let args = r.last_claude_args();
    assert_eq!(&args[..2], ["--resume", sid(3).as_str()]);
    assert_eq!(args.last().map(String::as_str), Some("high"), "fertig: ohne Anstoß {args:?}");
    assert_eq!(r.deck.store.slot_accounts.get("B1").map(|a| a.account.as_str()), Some("a2"));

    r.wt_agent("C2", 803);
    r.deck.tick(t + 1.0);
    r.deck.tick(t + 600.0);
    assert_eq!(launches(&r).len(), 3, "keiner doppelt");
    let snap = snapshot(&r);
    assert_eq!(snap["session"], json!({"boot": NEW.0, "logon": NEW.1}));
    assert_eq!(slots_in_snapshot(&r), ["B1", "B3", "C2"]);
    let b1 = &snap["chats"][0];
    assert_eq!((b1["session_id"].as_str(), b1["account"]["account"].as_str(), b1.get("restoring")), (Some(sid(1).as_str()), Some("a2"), None));
}

#[test]
fn a_deck_restart_while_the_windows_live_opens_nothing() {
    let mut r = rig();
    r.wt_block("B", "Repos");
    r.session.set(NEW.0, NEW.1);
    write_snapshot(&r, NEW, vec![chat("B1", "B", 0, "running", 1, NEW.1 + 60.0), chat("B2", "B", 1, "idle", 2, NEW.1 + 70.0)]);
    shell_at(&r, "B1", 701, NEW.1 + 60.0);
    shell_at(&r, "B2", 702, NEW.1 + 70.0);
    for i in 0..20 {
        r.deck.tick(T0 + i as f64 * 3.0);
    }
    assert!(launches(&r).is_empty());
    assert_eq!(slots_in_snapshot(&r), ["B1", "B2"]);
}

#[test]
fn chats_that_died_without_a_restart_of_windows_stay_closed() {
    let mut r = rig();
    r.wt_block("B", "Repos");
    r.session.set(NEW.0, NEW.1);
    write_snapshot(&r, NEW, vec![chat("B1", "B", 0, "running", 1, NEW.1 + 60.0)]);
    dead_shell(&r, "B1", 701, NEW.1 + 60.0);
    r.desk.set_input_idle(3600.0);
    for i in 0..20 {
        r.deck.tick(T0 + i as f64 * 3.0);
    }
    assert!(launches(&r).is_empty());
    assert!(slots_in_snapshot(&r).is_empty(), "aus dem Abbild ausgetragen");
}

/// Block B mit zwei offenen Chats in der laufenden Sitzung, schon im Abbild.
pub(crate) fn two_open_chats() -> Rig {
    let mut r = rig();
    r.wt_block("B", "Repos");
    r.session.set(NEW.0, NEW.1);
    for (slot, pid, n) in [("B1", 41, 1), ("B2", 42, 2)] {
        shell_at(&r, slot, pid, NEW.1 + 60.0);
        let transcript = r.deck.paths.app_dir.join(format!("{slot}.jsonl"));
        std::fs::write(&transcript, "{}\n").unwrap();
        r.state(slot, json!({"slot": slot, "status": "running", "ts": T0 - 10.0, "session_id": sid(n), "transcript": transcript.to_string_lossy()}));
    }
    r.deck.tick(T0);
    assert_eq!(slots_in_snapshot(&r), ["B1", "B2"]);
    r
}

#[test]
fn a_chat_closed_on_its_tile_leaves_the_snapshot_at_once_and_never_comes_back() {
    let mut r = two_open_chats();
    r.deck.close_agent("B1");
    r.procs.alive.lock().unwrap().remove(&41);
    r.deck.tick(T0 + 1.0);
    assert_eq!(slots_in_snapshot(&r), ["B2"]);
    reboot(&mut r);
    r.deck.tick(T0 + 200.0);
    r.deck.tick(T0 + 200.0 + START_DELAY_S);
    assert_eq!(window_names(&r), ["B2"]);
}

#[test]
fn a_chat_closed_by_its_window_cross_stays_in_the_snapshot_only_for_the_grace() {
    let mut r = two_open_chats();
    r.desk.set_input_idle(1.0);
    r.procs.alive.lock().unwrap().remove(&41);
    r.deck.tick(T0 + 1.0);
    assert_eq!(slots_in_snapshot(&r), ["B1", "B2"], "beim Herunterfahren sähe es genauso aus");
    assert!(snapshot(&r)["chats"][0]["closed_at"].is_number());
    r.deck.tick(T0 + 1.0 + CLOSE_GRACE_S);
    assert_eq!(slots_in_snapshot(&r), ["B2"]);
    assert!(launches(&r).is_empty(), "kein Fortsetzen nach einem Absturz");
}

#[test]
fn a_chat_closed_by_its_window_cross_shortly_before_shutting_down_does_not_come_back() {
    let mut r = two_open_chats();
    r.desk.set_input_idle(1.0);
    r.procs.alive.lock().unwrap().remove(&41);
    r.deck.tick(T0 + 1.0);
    r.deck.restore.ending.store(ENDING, Ordering::SeqCst);
    r.deck.tick(T0 + 30.0);
    reboot(&mut r);
    r.deck.tick(T0 + 300.0);
    r.deck.tick(T0 + 300.0 + START_DELAY_S);
    assert_eq!(window_names(&r), ["B2"]);
}

#[test]
fn shutting_down_freezes_the_snapshot_and_resumes_nothing_until_the_next_start() {
    let mut r = two_open_chats();
    r.desk.set_input_idle(1.0);
    r.deck.restore.ending.store(ENDING, Ordering::SeqCst);
    r.procs.alive.lock().unwrap().clear();
    r.deck.tick(T0 + 1.0);
    r.desk.set_input_idle(3600.0);
    r.deck.tick(T0 + 2.0);
    assert!(r.deck.resumes.is_empty(), "Windows beendet die Fenster, das ist kein Absturz");
    assert_eq!(slots_in_snapshot(&r), ["B1", "B2"]);
    assert!(snapshot(&r)["frozen_at"].is_number());
    r.deck.tick(T0 + 90.0);
    assert!(launches(&r).is_empty());

    reboot(&mut r);
    let mut t = T0 + 400.0;
    r.deck.tick(t);
    for (slot, pid) in [("B1", 51), ("B2", 52)] {
        t += START_DELAY_S;
        r.deck.tick(t);
        r.wt_agent(slot, pid);
        t += 1.0;
        r.deck.tick(t);
    }
    assert_eq!(window_names(&r), ["B1", "B2"]);
    let args = r.last_claude_args();
    assert_eq!(&args[..2], ["--resume", sid(2).as_str()]);
}

#[test]
fn parked_chats_come_back_hidden_on_their_side_of_the_shelf() {
    let mut r = rig();
    r.wt_block("B", "Repos");
    let mut b2 = chat("B2", "B", 1, "idle", 2, OLD.1 + 60.0);
    b2["side"] = json!("right");
    write_snapshot(&r, OLD, vec![chat("B1", "B", 0, "idle", 1, OLD.1 + 60.0), b2]);
    r.session.set(NEW.0, NEW.1);
    r.desk.add_wt(Hwnd(92), "B2", Rect::new(0, 0, 800, 600), false);
    r.deck.tick(T0);
    let parked = Parked::load(deck_core::paths::load_json(&r.deck.paths.app_dir.join(standby::FILE)));
    assert_eq!(parked.side_of("B2"), Some(Side::Right), "vor der Ablage wieder eingetragen");
    assert_eq!(parked.side_of("B1"), None);
    r.deck.tick(T0 + START_DELAY_S);
    assert_eq!(window_names(&r), ["B1"], "die sichtbaren zuerst");
    r.wt_agent("B1", 51);
    r.deck.tick(T0 + START_DELAY_S + 1.0);
    r.deck.tick(T0 + START_DELAY_S + 1.0 + GAP_S);
    assert_eq!(window_names(&r), ["B1", "B2"]);
    assert_eq!(r.desk.visibility(), [(Hwnd(92), false)], "gleich wieder versteckt");
}

#[test]
fn a_resume_that_fails_at_once_shows_on_its_tile_and_is_not_tried_again() {
    let mut r = rig();
    r.wt_block("B", "Repos");
    write_snapshot(&r, OLD, vec![chat("B1", "B", 0, "running", 1, OLD.1 + 60.0)]);
    r.session.set(NEW.0, NEW.1);
    *r.procs.listed.lock().unwrap() = Some(Vec::new());
    r.deck.tick(T0);
    r.deck.tick(T0 + START_DELAY_S);
    r.wt_agent("B1", 51);
    r.deck.tick(T0 + START_DELAY_S + 1.0);
    let v = r.deck.tick(T0 + START_DELAY_S + 2.0 + LANDED_CHECK_S);
    assert_eq!(tile(&v, "B1").status_label, "Fortsetzen gescheitert");
    r.deck.tick(T0 + 900.0);
    assert_eq!(launches(&r).len(), 1);

    let mut ok = rig();
    ok.wt_block("B", "Repos");
    write_snapshot(&ok, OLD, vec![chat("B1", "B", 0, "running", 1, OLD.1 + 60.0)]);
    ok.session.set(NEW.0, NEW.1);
    *ok.procs.listed.lock().unwrap() = Some(vec![ProcessInfo { pid: 77, parent_pid: 51, exe: "claude.exe".into(), start: None }]);
    ok.deck.tick(T0);
    ok.deck.tick(T0 + START_DELAY_S);
    ok.wt_agent("B1", 51);
    ok.deck.tick(T0 + START_DELAY_S + 1.0);
    let v = ok.deck.tick(T0 + START_DELAY_S + 2.0 + LANDED_CHECK_S);
    assert_ne!(tile(&v, "B1").status_label, "Fortsetzen gescheitert");
}

#[test]
fn the_snapshot_is_written_only_when_something_changed() {
    let mut r = two_open_chats();
    let file = r.deck.paths.app_dir.join(FILE);
    std::fs::remove_file(&file).unwrap();
    r.deck.tick(T0 + 1.0);
    r.deck.tick(T0 + 2.0);
    assert!(!file.exists(), "unverändert: nicht neu geschrieben");
    shell_at(&r, "B3", 43, NEW.1 + 80.0);
    r.deck.tick(T0 + 3.0);
    assert_eq!(slots_in_snapshot(&r), ["B1", "B2", "B3"]);
}

#[test]
fn a_snapshot_frozen_at_shutdown_restores_right_away_after_the_restart() {
    let mut r = rig();
    r.wt_block("B", "Repos");
    let snap = json!({"version": 1, "session": {"boot": OLD.0, "logon": OLD.1}, "frozen_at": T0 - 30.0,
        "chats": [chat("B1", "B", 0, "idle", 1, OLD.1 + 60.0)]});
    std::fs::write(r.deck.paths.app_dir.join(FILE), snap.to_string()).unwrap();
    r.session.set(NEW.0, NEW.1);
    r.deck.tick(T0);
    assert!(!r.deck.session_ending(), "das Sitzungsende gehörte zum letzten Lauf");
    r.deck.tick(T0 + START_DELAY_S);
    assert_eq!(window_names(&r), ["B1"]);
}

#[test]
fn shells_that_died_just_before_the_end_of_session_message_are_not_resumed_while_shutting_down() {
    let mut r = two_open_chats();
    r.desk.set_input_idle(3600.0);
    r.procs.alive.lock().unwrap().clear();
    r.deck.tick(T0 + 1.0);
    assert_eq!(r.deck.resumes.len(), 2, "Windows Terminal ging vor der Meldung zu");
    r.deck.restore.ending.store(ENDING, Ordering::SeqCst);
    r.deck.tick(T0 + 2.0);
    r.deck.tick(T0 + 1.0 + RESUME_DELAY_S + 5.0);
    assert!(launches(&r).is_empty(), "beim Herunterfahren startet nichts");
    assert_eq!(slots_in_snapshot(&r), ["B1", "B2"]);
}
