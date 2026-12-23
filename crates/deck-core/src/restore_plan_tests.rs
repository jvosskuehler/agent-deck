use crate::restore::{Chat, Env, SessionKey, Shell, Snapshot, VERSION};
use crate::standby::Side;

use super::*;

const SID: &str = "f9cc922b-c282-46f1-afa7-97d71d17b0b9";
/// Shells starten bei Unix 1000 + pid.
const LOGON_BEFORE: f64 = 900.0;

fn chat(slot: &str, pos: usize, status: &str) -> Chat {
    let pid = slot[1..].parse::<u32>().unwrap() + 100 * u32::from(slot.as_bytes()[0] - b'A');
    Chat {
        slot: slot.into(),
        session_id: SID.into(),
        block: slot[..1].into(),
        pos,
        status: Some(status.into()),
        shell: Some(Shell { pid, created: 116_444_736_000_000_000 + (1_000 + i64::from(pid)) * 10_000_000 }),
        ..Chat::default()
    }
}

fn snap(chats: Vec<Chat>) -> Snapshot {
    Snapshot { version: VERSION, session: SessionKey { boot: 100.0, logon: LOGON_BEFORE }, frozen_at: None, chats }
}

fn run(s: &Snapshot, session: SessionKey, alive: &dyn Fn(&Shell) -> bool, tweak: impl FnOnce(&mut Context)) -> Decision {
    let open = |b: &str| b != "Z";
    let mut cx = Context { session, envs: &[Env::Windows], block_open: &open, alive };
    tweak(&mut cx);
    decide(s, &cx)
}

fn nobody(_: &Shell) -> bool {
    false
}

fn rebooted() -> SessionKey {
    SessionKey { boot: 50_000.0, logon: 50_030.0 }
}

fn slots(d: &Decision) -> Vec<&str> {
    d.plans.iter().map(|p| p.chat.slot.as_str()).collect()
}

#[test]
fn after_a_reboot_every_dead_chat_comes_back_block_by_block_in_its_order_and_parked_ones_last() {
    let mut parked = chat("A3", 0, "idle");
    parked.side = Some(Side::Left);
    let s = snap(vec![chat("B1", 1, "idle"), parked, chat("A2", 1, "running"), chat("A1", 0, "done"), chat("B7", 0, "waiting")]);
    let d = run(&s, rebooted(), &nobody, |_| {});
    assert!(d.new_session);
    assert_eq!(slots(&d), ["A1", "A2", "B7", "B1", "A3"]);
    let nudged: Vec<&str> = d.plans.iter().filter(|p| p.nudge).map(|p| p.chat.slot.as_str()).collect();
    assert_eq!(nudged, ["A2", "B7"], "nur wer mitten in der Arbeit war");
    assert!(d.plans.last().unwrap().hidden);
}

#[test]
fn after_fast_startup_the_boot_time_stays_but_the_new_logon_brings_them_back() {
    let s = snap(vec![chat("A1", 0, "idle")]);
    let d = run(&s, SessionKey { boot: 100.0, logon: 60_000.0 }, &nobody, |_| {});
    assert_eq!(slots(&d), ["A1"]);
}

#[test]
fn a_shell_from_before_this_logon_comes_back_even_when_the_snapshot_was_written_later() {
    // Das Deck schrieb in der neuen Sitzung, bevor es die Toten einplante (Absturz mitten drin).
    let mut s = snap(vec![chat("A1", 0, "idle")]);
    s.session = SessionKey { boot: 100.0, logon: 60_000.0 };
    let d = run(&s, SessionKey { boot: 100.0, logon: 60_000.0 }, &nobody, |_| {});
    assert_eq!(slots(&d), ["A1"]);
}

#[test]
fn a_deck_restart_with_living_windows_opens_nothing() {
    let s = snap(vec![chat("A1", 0, "idle"), chat("A2", 1, "running")]);
    let d = run(&s, s.session, &|_| true, |_| {});
    assert!(d.plans.is_empty());
    assert_eq!(log_line(&d), None, "nichts zu sagen");
}

#[test]
fn chats_that_died_in_this_session_while_the_deck_was_off_stay_closed() {
    let s = snap(vec![chat("A1", 0, "idle")]);
    let d = run(&s, s.session, &nobody, |_| {});
    assert_eq!(d.skipped, vec![("A1".to_string(), Skip::SameSession)]);
    assert!(log_line(&d).unwrap().starts_with("Keine neue Sitzung"));
}

#[test]
fn after_windows_called_off_a_shutdown_the_chats_it_had_closed_come_back_without_a_reboot() {
    // Ein anderes Programm hielt das Herunterfahren auf, Windows brach es ab; Terminals und
    // Deck waren da schon zu, das Abbild blieb eingefroren.
    let mut early = chat("A2", 1, "idle");
    early.closed_at = Some(970.0);
    let mut s = snap(vec![chat("A1", 0, "running"), early, chat("A3", 2, "idle")]);
    s.frozen_at = Some(1_005.0);
    let still_open = |sh: &Shell| sh.pid == 3;
    let d = run(&s, s.session, &still_open, |_| {});
    assert!(!d.new_session);
    assert_eq!(slots(&d), ["A1"]);
    assert!(d.plans[0].nudge);
    assert_eq!(d.skipped, vec![("A2".to_string(), Skip::ClosedByUser), ("A3".to_string(), Skip::Alive)]);
}

#[test]
fn a_chat_still_being_restored_comes_back_after_a_deck_restart_in_the_same_session() {
    let mut c = chat("A1", 0, "idle");
    c.restoring = true;
    let s = snap(vec![c]);
    let d = run(&s, s.session, &nobody, |_| {});
    assert_eq!(slots(&d), ["A1"]);
}

#[test]
fn a_chat_closed_shortly_before_a_reported_session_end_comes_back_one_closed_well_before_not() {
    let mut late = chat("A1", 0, "idle");
    late.closed_at = Some(1_000.0);
    let mut early = chat("A2", 1, "idle");
    early.closed_at = Some(970.0);
    let mut s = snap(vec![late, early]);
    s.frozen_at = Some(1_005.0);
    let d = run(&s, rebooted(), &nobody, |_| {});
    assert_eq!(slots(&d), ["A1"]);
    assert_eq!(d.skipped, vec![("A2".to_string(), Skip::ClosedByUser)]);
    assert_eq!(d.plans[0].chat.closed_at, None);
}

#[test]
fn without_a_reported_session_end_a_chat_still_in_its_grace_period_comes_back() {
    let mut c = chat("A1", 0, "idle");
    c.closed_at = Some(1_000.0);
    let d = run(&snap(vec![c]), rebooted(), &nobody, |_| {});
    assert_eq!(slots(&d), ["A1"]);
}

#[test]
fn the_environment_and_the_block_can_each_keep_a_chat_closed() {
    let mut wsl = chat("A2", 1, "idle");
    wsl.env = Env::Wsl;
    let s = snap(vec![chat("A1", 0, "idle"), wsl, chat("Z1", 0, "idle")]);
    let d = run(&s, rebooted(), &nobody, |_| {});
    assert_eq!(slots(&d), ["A1"]);
    assert_eq!(d.skipped, vec![("A2".to_string(), Skip::OtherEnv), ("Z1".to_string(), Skip::NoBlock)]);
}

fn plans(n: usize) -> Vec<Plan> {
    (1..=n).map(|i| Plan { chat: chat(&format!("A{i}"), i - 1, "idle"), nudge: false, hidden: false }).collect()
}

#[test]
fn the_queue_opens_one_window_at_a_time_after_a_short_wait_and_with_a_gap() {
    let mut q = Queue::new(plans(3), 0.0);
    let none = |_: &str| false;
    assert_eq!(q.step(START_DELAY_S - 0.1, none).1, None, "erst nach der Anlaufzeit");
    let (_, i) = q.step(START_DELAY_S, none);
    assert_eq!(q.plan(i.unwrap()).chat.slot, "A1");
    q.launched(0, Some("A1".into()), START_DELAY_S);
    assert_eq!(q.step(START_DELAY_S + 10.0, none).1, None, "A1 ist noch unterwegs");
    let a1 = |s: &str| s == "A1";
    let (events, next) = q.step(START_DELAY_S + 11.0, a1);
    assert!(matches!(&events[..], [Event::Confirmed(p, n)] if p.chat.slot == "A1" && n == "A1"));
    assert_eq!(next, None, "Abstand zum nächsten");
    let (_, next) = q.step(START_DELAY_S + 11.0 + GAP_S, a1);
    assert_eq!(q.plan(next.unwrap()).chat.slot, "A2");
    assert_eq!(q.holds(), ["A2", "A3"]);
}

#[test]
fn a_window_that_never_comes_is_tried_twice_then_the_queue_moves_on() {
    let mut q = Queue::new(plans(2), 0.0);
    let none = |_: &str| false;
    let mut t = START_DELAY_S;
    let mut gave_up = Vec::new();
    for _ in 0..400 {
        let (events, next) = q.step(t, none);
        gave_up.extend(events.into_iter().filter_map(|e| if let Event::GaveUp(p, tries) = e { Some((p.chat.slot, tries)) } else { None }));
        if let Some(i) = next {
            let slot = q.plan(i).chat.slot.clone();
            q.launched(i, Some(slot), t);
        }
        t += 5.0;
    }
    gave_up.sort();
    assert_eq!(gave_up, [("A1".to_string(), 2), ("A2".to_string(), 2)]);
    assert!(q.is_empty());
}

#[test]
fn a_start_that_was_not_accepted_does_not_hold_up_the_queue() {
    let mut q = Queue::new(plans(2), 0.0);
    let none = |_: &str| false;
    let (_, i) = q.step(START_DELAY_S, none);
    q.launched(i.unwrap(), None, START_DELAY_S);
    let (_, next) = q.step(START_DELAY_S + GAP_S, none);
    assert_eq!(next.map(|i| q.plan(i).chat.slot.clone()).as_deref(), Some("A2"), "der nächste kommt gleich dran");
}

#[test]
fn a_window_that_comes_late_is_taken_as_restored_and_never_opened_twice() {
    let mut q = Queue::new(plans(1), 0.0);
    let mut t = START_DELAY_S;
    let (_, i) = q.step(t, |_| false);
    q.launched(i.unwrap(), Some("A1".into()), t);
    let mut starts = 1;
    let mut confirmed = Vec::new();
    for _ in 0..60 {
        t += 2.0;
        // Das Fenster kommt erst nach der Wartezeit.
        let up = t > START_DELAY_S + crate::crash_resume::LAUNCH_WAIT_S + 30.0;
        let (events, next) = q.step(t, |s| up && s == "A1");
        confirmed.extend(events.into_iter().filter_map(|e| if let Event::Confirmed(_, n) = e { Some(n) } else { None }));
        if let Some(i) = next {
            starts += 1;
            q.launched(i, Some("A1".into()), t);
        }
    }
    assert_eq!((starts, confirmed), (1, vec!["A1".to_string()]));
}

#[test]
fn a_window_already_open_under_its_name_counts_as_restored_without_opening_another() {
    let mut q = Queue::new(plans(2), 0.0);
    let a1 = |s: &str| s == "A1";
    let (events, next) = q.step(START_DELAY_S, a1);
    assert!(matches!(&events[..], [Event::Found(p)] if p.chat.slot == "A1"), "{events:?}");
    assert_eq!(next.map(|i| q.plan(i).chat.slot.clone()).as_deref(), Some("A2"));
}

#[test]
fn the_snapshot_keeps_only_whether_a_chat_was_working_and_still_reads_the_old_raw_status() {
    for raw in ["thinking", "running", "waiting"] {
        assert_eq!(status_summary(Some(raw)).as_deref(), Some("working"), "{raw}");
    }
    for raw in ["idle", "done", "stopped"] {
        assert_eq!(status_summary(Some(raw)).as_deref(), Some("idle"), "{raw}");
    }
    assert_eq!(status_summary(None), None);
    assert!(was_working(Some("working")));
    assert!(was_working(Some("running")), "altes Format");
    assert!(!was_working(Some("idle")));
}
