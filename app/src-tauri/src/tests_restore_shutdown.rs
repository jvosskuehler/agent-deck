//! Herunterfahren, das länger dauert, und Neustarts ohne Nutzer (`restore.rs`,
//! `crash_resume.rs`) gegen Attrappen.

use std::sync::atomic::Ordering;

use deck_core::restore::{CLOSE_GRACE_S, FREEZE_MAX_S};
use deck_core::restore_plan::START_DELAY_S;
use serde_json::json;

use crate::restore::{ENDING, Restore};
use crate::tests::{Rig, rig};
use crate::tests_accounts::shell_at;
use crate::tests_restore::{NEW, T0, reboot, sid, slots_in_snapshot, two_open_chats, window_names};

/// Nach dem Neustart alle wiederherstellen; liefert die Namen der geöffneten Fenster.
fn restore_all(r: &mut Rig, from: f64) -> Vec<String> {
    reboot(r);
    open_all(r, from)
}

fn open_all(r: &mut Rig, from: f64) -> Vec<String> {
    let mut t = from;
    r.deck.tick(t);
    for i in 0..10 {
        t += START_DELAY_S;
        r.deck.tick(t);
        for (n, name) in window_names(r).iter().enumerate() {
            if !r.deck.paths.state_dir.join(format!("{name}.wtpid")).exists() {
                r.wt_agent(name, 950 + i * 10 + n as u32);
            }
        }
        r.deck.tick(t + 1.0);
    }
    window_names(r)
}

fn end_of_session(r: &mut Rig, at: f64) {
    r.deck.restore.ending.store(ENDING, Ordering::SeqCst);
    r.deck.tick(at);
}

#[test]
fn a_shutdown_held_up_by_another_program_after_the_user_clicked_restart_still_restores_every_chat() {
    let mut r = two_open_chats();
    // Wer eben „Neu starten“ klickte, war gerade an der Maus; Windows Terminal geht zuerst zu.
    r.desk.set_input_idle(1.0);
    r.procs.alive.lock().unwrap().clear();
    r.deck.tick(T0 + 1.0);
    r.deck.tick(T0 + 2.0 + CLOSE_GRACE_S + 100.0);
    assert_eq!(slots_in_snapshot(&r), ["B1", "B2"], "beide zugleich weg: nicht der Nutzer");
    end_of_session(&mut r, T0 + 160.0);
    assert_eq!(restore_all(&mut r, T0 + 400.0), ["B1", "B2"]);
}

#[test]
fn a_shutdown_waiting_longer_than_the_freeze_keeps_the_frozen_snapshot() {
    let mut r = two_open_chats();
    r.desk.set_input_idle(1.0);
    end_of_session(&mut r, T0 + 1.0);
    r.procs.alive.lock().unwrap().clear();
    r.deck.tick(T0 + 2.0);
    r.deck.tick(T0 + 2.0 + FREEZE_MAX_S + 60.0);
    assert!(r.deck.session_ending(), "kein Fenster lebt: es taut nicht auf");
    assert!(r.deck.resumes.is_empty());
    // Das spätere `WM_ENDSESSION`.
    end_of_session(&mut r, T0 + 2.0 + FREEZE_MAX_S + 70.0);
    assert_eq!(slots_in_snapshot(&r), ["B1", "B2"]);
    assert_eq!(restore_all(&mut r, T0 + 600.0), ["B1", "B2"]);
}

#[test]
fn a_lone_window_closed_by_hand_long_before_shutting_down_stays_closed() {
    let mut r = two_open_chats();
    r.desk.set_input_idle(1.0);
    r.procs.alive.lock().unwrap().remove(&41);
    r.deck.tick(T0 + 1.0);
    r.deck.tick(T0 + 2.0 + CLOSE_GRACE_S);
    assert_eq!(slots_in_snapshot(&r), ["B2"]);
    end_of_session(&mut r, T0 + 600.0);
    r.procs.alive.lock().unwrap().clear();
    r.deck.tick(T0 + 601.0);
    assert_eq!(restore_all(&mut r, T0 + 900.0), ["B2"]);
}

#[test]
fn a_restart_at_night_without_anyone_at_the_machine_brings_fresh_chats_back_too() {
    let mut r = rig();
    r.wt_block("B", "Repos");
    r.session.set(NEW.0, NEW.1);
    shell_at(&r, "B1", 41, NEW.1 + 60.0);
    shell_at(&r, "B2", 42, NEW.1 + 70.0);
    let transcript = r.deck.paths.app_dir.join("B1.jsonl");
    std::fs::write(&transcript, "{}\n").unwrap();
    r.state("B1", json!({"slot": "B1", "status": "idle", "ts": T0 - 10.0, "session_id": sid(1), "transcript": transcript.to_string_lossy()}));
    r.state("B2", json!({"slot": "B2", "status": "idle", "ts": T0 - 10.0}));
    r.deck.tick(T0);
    assert_eq!(slots_in_snapshot(&r), ["B1", "B2"]);
    // Windows Update startet nachts neu: niemand am Rechner, die Meldung kommt nicht an.
    r.desk.set_input_idle(3600.0);
    r.procs.alive.lock().unwrap().clear();
    r.deck.tick(T0 + 1.0);
    r.deck.tick(T0 + 5.0);
    assert_eq!(slots_in_snapshot(&r), ["B1", "B2"], "der frische B2 bleibt im Abbild");
    let names = restore_all(&mut r, T0 + 400.0);
    assert_eq!(names, ["B1", "B2"]);
}

#[test]
fn a_deck_started_again_after_windows_called_off_the_shutdown_reopens_the_chats_windows_had_closed() {
    let mut r = two_open_chats();
    r.desk.set_input_idle(1.0);
    end_of_session(&mut r, T0 + 1.0);
    r.procs.alive.lock().unwrap().clear();
    r.deck.tick(T0 + 2.0);
    // Ein anderes Programm hielt auf, Windows brach ab: das Deck ist zu und wird in derselben
    // Sitzung von Hand neu gestartet.
    r.deck.restore = Restore::default();
    r.deck.restore.session = r.session.clone();
    r.deck.resumes.clear();
    assert_eq!(open_all(&mut r, T0 + 300.0), ["B1", "B2"]);
}
