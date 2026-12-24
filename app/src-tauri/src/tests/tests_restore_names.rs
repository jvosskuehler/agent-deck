//! Namen beim Wiederherstellen (`restore.rs`) gegen Attrappen: wer wartet, behält seinen
//! Slot-Namen, neue Agenten bekommen Namen dahinter.

use std::collections::BTreeMap;

use deck_core::crash_resume::RESUME_DELAY_S;
use deck_core::restore_plan::START_DELAY_S;
use deck_core::standby::{self, Parked, Side};
use deck_win::{Hwnd, Rect};
use serde_json::{Value, json};

use crate::tests::Rig;
use crate::tests_accounts::{entry, launches, three_accounts};
use crate::tests_restore::{NEW, OLD, T0, chat, dead_shell, sid, snapshot, two_open_chats, window_names, write_snapshot};

/// Die claude-Argumente je geöffnetem Fenster.
fn args_by_window(r: &Rig) -> BTreeMap<String, Vec<String>> {
    launches(r)
        .iter()
        .filter_map(|argv| {
            let name = argv.iter().find_map(|a| a.strip_prefix("deck-"))?.to_string();
            let spec = deck_core::wt::decode_spec(argv.last()?)?;
            Some((name, serde_json::from_value(spec["args"].clone()).ok()?))
        })
        .collect()
}

/// Jedes geöffnete Fenster bekommt eine lebende Shell (pid 900 + Platz in der Startfolge).
fn windows_come_up(r: &Rig) {
    for (i, name) in window_names(r).iter().enumerate() {
        if !r.deck.paths.state_dir.join(format!("{name}.wtpid")).exists() {
            r.wt_agent(name, 900 + i as u32);
        }
    }
}

/// Vier Chats in Block B vor dem Neustart, auf drei Konten, B4 rechts in der Ablage.
fn four_chats_before_a_restart() -> Rig {
    let r = three_accounts();
    let mut chats = Vec::new();
    for (slot, pos, account, n) in [("B1", 0, Some("a2"), 1), ("B2", 1, Some("a3"), 2), ("B3", 2, None, 3), ("B4", 3, Some("a2"), 4)] {
        let mut c = chat(slot, "B", pos, "idle", n, OLD.1 + 60.0);
        if let Some(a) = account {
            c["account"] = serde_json::to_value(entry(a, true, None)).unwrap();
        }
        if slot == "B4" {
            c["side"] = json!("right");
        }
        chats.push(c);
        dead_shell(&r, slot, 700 + n, OLD.1 + 60.0);
    }
    write_snapshot(&r, OLD, chats);
    r.session.set(NEW.0, NEW.1);
    r.desk.set_input_idle(3600.0);
    r.desk.add_wt(Hwnd(94), "B4", Rect::new(0, 0, 800, 600), false);
    r
}

#[test]
fn new_agents_started_while_chats_are_being_restored_get_names_behind_the_waiting_ones() {
    let mut r = four_chats_before_a_restart();
    let mut t = T0;
    r.deck.tick(t);
    t += START_DELAY_S;
    r.deck.tick(t);
    assert_eq!(window_names(&r), ["B1"]);
    windows_come_up(&r);
    t += 1.0;
    r.deck.tick(t);
    r.deck.create_agent("B", t);
    r.deck.create_agent("B", t);
    assert_eq!(window_names(&r)[1..], ["B5", "B6"], "die wartenden Namen B2 bis B4 bleiben frei");
    for _ in 0..40 {
        windows_come_up(&r);
        t += 1.0;
        r.deck.tick(t);
    }
    let mut names = window_names(&r);
    names.sort();
    assert_eq!(names, ["B1", "B2", "B3", "B4", "B5", "B6"], "jeder genau einmal");
    let args = args_by_window(&r);
    for (slot, n) in [("B1", 1), ("B2", 2), ("B3", 3), ("B4", 4)] {
        assert_eq!(args[slot][..2], ["--resume".to_string(), sid(n)], "{slot} unter seinem Namen mit seiner Session");
    }
    assert!(!args["B5"].contains(&"--resume".to_string()));
    let account = |s: &str| r.deck.store.slot_accounts.get(s).map(|a| a.account.clone());
    assert_eq!((account("B1"), account("B2"), account("B4")), (Some("a2".into()), Some("a3".into()), Some("a2".into())), "ihr Konto blieb");
    let parked = Parked::load(deck_core::paths::load_json(&r.deck.paths.app_dir.join(standby::FILE)));
    assert_eq!((parked.side_of("B4"), parked.side_of("B5"), parked.side_of("B6")), (Some(Side::Right), None, None));

    let snap = snapshot(&r);
    let sessions: Vec<&str> = snap["chats"].as_array().unwrap().iter().filter_map(|c| c["session_id"].as_str()).filter(|s| !s.is_empty()).collect();
    let mut unique = sessions.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(sessions.len(), unique.len(), "keine Session doppelt: {snap}");
    let of = |slot: &str| snap["chats"].as_array().unwrap().iter().find(|c| c["slot"] == slot).map(|c| c["session_id"].clone()).unwrap_or(Value::Null);
    assert_eq!((of("B2"), of("B5")), (json!(sid(2)), json!("")), "der neue erbt nichts");
}

#[test]
fn a_new_agent_does_not_take_the_name_of_a_crashed_chat_waiting_to_be_resumed() {
    let mut r = two_open_chats();
    r.desk.set_input_idle(3600.0);
    r.procs.alive.lock().unwrap().remove(&42);
    r.deck.tick(T0 + 1.0);
    assert_eq!(r.deck.resumes.len(), 1, "B2 wird gleich fortgesetzt");
    r.deck.create_agent("B", T0 + 2.0);
    assert_eq!(window_names(&r), ["B3"]);
    r.wt_agent("B3", 903);
    r.deck.tick(T0 + 2.0 + RESUME_DELAY_S);
    assert_eq!(window_names(&r), ["B3", "B2"], "B2 kommt unter seinem Namen zurück");
}
