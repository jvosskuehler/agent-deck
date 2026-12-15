use std::collections::BTreeSet;

use serde_json::json;

use super::*;

const SID: &str = "f9cc922b-c282-46f1-afa7-97d71d17b0b9";

fn key(boot: f64, logon: f64) -> SessionKey {
    SessionKey { boot, logon }
}

pub(crate) fn chat(slot: &str, pid: u32) -> Chat {
    Chat {
        slot: slot.into(),
        session_id: SID.into(),
        block: slot[..1].into(),
        shell: Some(Shell { pid, created: 116_444_736_000_000_000 + i64::from(pid) * 10_000_000 }),
        ..Chat::default()
    }
}

/// Wie [`chat`], mit einer eigenen Session.
fn other(slot: &str, pid: u32) -> Chat {
    Chat { session_id: "0a1b2c3d-c282-46f1-afa7-97d71d17b0b8".into(), ..chat(slot, pid) }
}

fn none() -> BTreeSet<String> {
    BTreeSet::new()
}

#[test]
fn a_new_boot_or_a_new_logon_is_a_new_session_but_a_drifting_clock_is_not() {
    let before = key(1_000.0, 1_060.0);
    assert!(key(9_000.0, 9_050.0).differs_from(&before), "Neustart");
    assert!(key(1_000.0, 9_050.0).differs_from(&before), "Schnellstart: gleiche Startzeit, neue Anmeldung");
    assert!(!key(1_030.0, 1_060.0).differs_from(&before), "Uhr nachgestellt");
    assert!(!key(0.0, 0.0).differs_from(&before), "unbekannt ist kein Wechsel");
}

#[test]
fn a_shell_started_before_this_logon_belongs_to_an_earlier_session() {
    let now = key(1_000.0, 5_000.0);
    assert!(now.began_after(4_000.0));
    assert!(!now.began_after(5_002.0), "ein paar Sekunden Spiel zwischen den Uhren");
    assert!(!key(0.0, 0.0).began_after(4_000.0));
}

#[test]
fn a_broken_or_foreign_file_is_an_empty_snapshot_and_one_broken_chat_falls_out_alone() {
    assert_eq!(Snapshot::load(None), Snapshot::default());
    assert_eq!(Snapshot::load(Some(json!([1, 2]))), Snapshot::default());
    assert_eq!(Snapshot::load(Some(json!({"version": 99, "chats": []}))), Snapshot::default());
    let v = json!({"version": 1, "session": {"boot": 1.0, "logon": 2.0}, "chats": [{"slot": "A1", "block": "A", "session_id": SID}, {"slot": 5}, {"block": "B"}]});
    let s = Snapshot::load(Some(v));
    assert_eq!(s.chats.len(), 1);
    assert_eq!(s.session, key(1.0, 2.0));
}

#[test]
fn the_snapshot_survives_a_round_trip_through_its_file() {
    let mut c = chat("B4", 40);
    c.side = Some(Side::Right);
    c.account = Some(SlotAccount { account: "a2".into(), pinned: true, pin_to: None });
    c.env = Env::Wsl;
    let s = Snapshot { version: VERSION, session: key(1.0, 2.0), frozen_at: None, chats: vec![c] };
    let v = s.to_value();
    assert_eq!(v["chats"][0]["side"], "right");
    assert_eq!(v["chats"][0]["env"], "wsl");
    assert_eq!(Snapshot::load(Some(v)), s);
}

#[test]
fn only_a_change_is_written() {
    let mut t = Tracker::new(Snapshot::default());
    t.observe(key(1.0, 2.0), vec![chat("A1", 10)], &none(), 100.0);
    assert!(t.take_write().is_some());
    t.observe(key(1.0, 2.0), vec![chat("A1", 10)], &none(), 100.4);
    assert!(t.take_write().is_none(), "nichts geändert");
}

#[test]
fn a_chat_without_shell_leaves_at_once_unless_it_is_held_for_coming_back() {
    let mut t = Tracker::new(Snapshot::default());
    t.observe(key(1.0, 2.0), vec![chat("A1", 10), chat("A2", 11)], &none(), 100.0);
    let held: BTreeSet<String> = ["A2".to_string()].into();
    t.observe(key(1.0, 2.0), vec![], &held, 101.0);
    let slots: Vec<&str> = t.snapshot().chats.iter().map(|c| c.slot.as_str()).collect();
    assert_eq!(slots, ["A2"]);
}

#[test]
fn a_chat_closed_by_its_window_cross_lingers_for_the_grace_period_then_leaves() {
    let mut t = Tracker::new(Snapshot::default());
    t.observe(key(1.0, 2.0), vec![chat("A1", 10)], &none(), 100.0);
    t.closed_by_user("A1", 101.0);
    t.observe(key(1.0, 2.0), vec![], &none(), 101.0 + CLOSE_GRACE_S - 1.0);
    assert_eq!(t.snapshot().chat("A1").and_then(|c| c.closed_at), Some(101.0));
    t.observe(key(1.0, 2.0), vec![], &none(), 101.0 + CLOSE_GRACE_S);
    assert!(t.snapshot().chats.is_empty());
}

#[test]
fn a_frozen_snapshot_keeps_every_chat_and_thaws_by_itself_only_while_a_shell_lives() {
    let mut t = Tracker::new(Snapshot::default());
    t.observe(key(1.0, 2.0), vec![chat("A1", 10), other("A2", 11)], &none(), 100.0);
    t.freeze(100.5);
    t.closed_by_user("A1", 100.6);
    t.observe(key(1.0, 2.0), vec![], &none(), 101.0);
    let c = t.snapshot().chat("A1").expect("bleibt");
    assert_eq!(c.closed_at, None, "nach dem Sitzungsende gilt nichts als selbst geschlossen");
    assert_eq!(t.snapshot().frozen_at, Some(100.5));
    // Ein anderes Programm hält das Herunterfahren auf: alles tot, das Abbild bleibt.
    t.observe(key(1.0, 2.0), vec![], &none(), 100.5 + FREEZE_MAX_S + 200.0);
    assert!(t.frozen());
    assert_eq!(t.snapshot().chats.len(), 2);
    // Doch abgebrochen, ein Fenster lebt: es taut auf, die Toten bleiben gemerkt.
    t.observe(key(1.0, 2.0), vec![other("A2", 11)], &none(), 100.5 + FREEZE_MAX_S + 300.0);
    assert!(!t.frozen());
    let a1 = t.snapshot().chat("A1").expect("starb beim Herunterfahren, bleibt");
    assert!(a1.kept);
    assert!(!t.snapshot().chat("A2").unwrap().kept);
}

#[test]
fn a_cancelled_end_of_session_keeps_the_chats_that_died_meanwhile() {
    let mut t = Tracker::new(Snapshot::default());
    t.observe(key(1.0, 2.0), vec![chat("A1", 10), other("A2", 11)], &none(), 100.0);
    t.freeze(101.0);
    t.thaw();
    t.observe(key(1.0, 2.0), vec![other("A2", 11)], &none(), 102.0);
    t.observe(key(1.0, 2.0), vec![other("A2", 11)], &none(), 5_000.0);
    let slots: Vec<&str> = t.snapshot().chats.iter().map(|c| c.slot.as_str()).collect();
    assert_eq!(slots, ["A1", "A2"]);
}

#[test]
fn a_kept_chat_stays_until_the_next_start_and_the_next_run_forgets_it() {
    let mut t = Tracker::new(Snapshot::default());
    t.observe(key(1.0, 2.0), vec![chat("A1", 10)], &none(), 100.0);
    t.keep("A1");
    t.observe(key(1.0, 2.0), vec![], &none(), 100_000.0);
    assert!(t.snapshot().chat("A1").is_some_and(|c| c.kept));
    let mut next = Tracker::new(t.snapshot().clone());
    next.start_run();
    next.observe(key(1.0, 2.0), vec![], &none(), 100_001.0);
    assert!(next.snapshot().chats.is_empty(), "was der neue Lauf nicht wiederherstellt, fällt heraus");
}

fn ended(slot: &str) -> Ended {
    Ended { slot: slot.into(), by_deck: false, at_start: false, restart_cut: None }
}

#[test]
fn several_windows_gone_in_one_tick_died_together_closing_by_the_deck_and_at_start_do_not_count() {
    assert!(!died_together(&[ended("A1")]));
    assert!(died_together(&[ended("A1"), ended("A2")]));
    let by_deck = Ended { by_deck: true, ..ended("A2") };
    let at_start = Ended { at_start: true, ..ended("A3") };
    assert!(!died_together(&[ended("A1"), by_deck, at_start]));
}

#[test]
fn only_a_lone_window_closed_by_hand_leaves_after_the_grace_whatever_died_without_the_user_stays() {
    let user = Verdict::UserActive(2.0);
    assert_eq!(after_end(&user, false), AfterEnd::Grace, "einzeln selbst geschlossen");
    assert_eq!(after_end(&user, true), AfterEnd::Keep, "mehrere zugleich: Windows oder Absturz, nicht der Nutzer");
    for v in [Verdict::NoSession, Verdict::NoBlock, Verdict::TooOften] {
        assert_eq!(after_end(&v, false), AfterEnd::Keep, "{v:?}: frische Chats kommen nach dem Neustart wieder");
    }
    for v in [Verdict::ByDeck, Verdict::AtStart] {
        assert_eq!(after_end(&v, true), AfterEnd::Forget);
    }
}

#[test]
fn a_resumed_chat_keeps_its_session_but_a_new_chat_in_a_recycled_slot_inherits_nothing() {
    let mut t = Tracker::new(Snapshot::default());
    let mut old = chat("A1", 10);
    old.cwd = Some("C:/r".into());
    t.mark_restoring(&[old]);
    let mut back = chat("A1", 20);
    back.session_id.clear();
    t.observe(key(1.0, 2.0), vec![back.clone()], &none(), 100.0);
    let c = t.snapshot().chat("A1").unwrap();
    assert_eq!((c.session_id.as_str(), c.cwd.as_deref(), c.restoring), (SID, Some("C:/r"), false));

    let mut fresh = chat("A1", 30);
    fresh.session_id.clear();
    t.observe(key(1.0, 2.0), vec![fresh], &none(), 101.0);
    assert_eq!(t.snapshot().chat("A1").unwrap().session_id, "", "andere Shell, kein Erbe");
}

fn session_of<'a>(t: &'a Tracker, slot: &str) -> Option<&'a str> {
    t.snapshot().chat(slot).map(|c| c.session_id.as_str())
}

#[test]
fn a_chat_restored_under_another_name_takes_its_entry_along_and_the_old_name_inherits_nothing() {
    let mut t = Tracker::new(Snapshot::default());
    let mut old = chat("A2", 10);
    old.cwd = Some("C:/r".into());
    t.mark_restoring(&[old]);
    t.launched_as("A2", "A3");
    let (mut foreign, mut back) = (chat("A2", 30), chat("A3", 20));
    foreign.session_id.clear();
    back.session_id.clear();
    t.observe(key(1.0, 2.0), vec![foreign, back], &none(), 100.0);
    assert_eq!(session_of(&t, "A2"), Some(""), "der fremde Agent im alten Namen erbt nichts");
    assert_eq!(session_of(&t, "A3"), Some(SID));
    assert_eq!(t.snapshot().chat("A3").and_then(|c| c.cwd.as_deref()), Some("C:/r"));
}

#[test]
fn a_session_never_belongs_to_two_slots() {
    // Geerbt gegen selbst gemeldet: wer sie meldet, behält sie.
    let mut t = Tracker::new(Snapshot::default());
    t.mark_restoring(&[chat("A2", 10)]);
    let mut heir = chat("A2", 30);
    heir.session_id.clear();
    t.observe(key(1.0, 2.0), vec![heir, chat("A3", 20)], &none(), 100.0);
    assert_eq!((session_of(&t, "A2"), session_of(&t, "A3")), (Some(""), Some(SID)));

    // Ein gehaltener Toter neben dem offenen Fenster derselben Session fällt heraus.
    let mut t = Tracker::new(Snapshot::default());
    t.observe(key(1.0, 2.0), vec![chat("A5", 10)], &none(), 100.0);
    let held: BTreeSet<String> = ["A5".to_string()].into();
    t.observe(key(1.0, 2.0), vec![chat("A7", 20)], &held, 101.0);
    let slots: Vec<&str> = t.snapshot().chats.iter().map(|c| c.slot.as_str()).collect();
    assert_eq!(slots, ["A7"]);

    // Zwei offene melden dieselbe: die ältere Shell behält sie.
    let mut t = Tracker::new(Snapshot::default());
    t.observe(key(1.0, 2.0), vec![chat("A1", 40), chat("A4", 15)], &none(), 100.0);
    assert_eq!((session_of(&t, "A1"), session_of(&t, "A4")), (Some(""), Some(SID)));
}
