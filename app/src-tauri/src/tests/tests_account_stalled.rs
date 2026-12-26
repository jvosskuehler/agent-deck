//! Umzüge, die hängen blieben: ein Chat, der in sein Limit lief, zählt als fertig
//! (`deck_core::api_stop`); ein wartender Umzug nennt seinen Grund und geht von Hand sofort
//! (`account_menu.rs`); nach dem Fortsetzen stimmt der Status. Alles gegen Attrappen.

use std::fs;

use deck_core::account_settle::SETTLE_S;
use deck_core::account_wait::MoveWait;
use deck_core::accounts::MAIN;
use deck_core::view::Status;
use deck_win::procs::ProcessInfo;
use serde_json::json;

use crate::account_moves::LANDED_CHECK_S;
use crate::tests::Rig;
use crate::tests_accounts::{agent, dir_of, entry, full, killed, launches, shell_at, state_on_disk, three_accounts, tile};

const SID: &str = "f9cc922b-c282-46f1-afa7-97d71d17b0b9";
const T0: f64 = 5_000.0;

/// Das Transcript des Agenten endet mit einer Limit-Meldung von 01:23:15 (Unix 4995), fünf
/// Sekunden nach seiner letzten Meldung (`agent` stempelt `T0 - 10`).
fn hit_the_limit(r: &Rig, slot: &str) {
    let prompt = json!({"type": "user", "isSidechain": false, "timestamp": "1970-01-01T01:23:10.500Z", "message": {"role": "user", "content": "Weiter"}});
    let error = json!({"type": "assistant", "isSidechain": false, "timestamp": "1970-01-01T01:23:15.000Z", "isApiErrorMessage": true, "error": "rate_limit",
        "message": {"role": "assistant", "content": [{"type": "text", "text": "You've hit your 5-hour limit"}]}});
    fs::write(r.deck.paths.app_dir.join(format!("{slot}.jsonl")), format!("{prompt}\n{error}\n{}\n", json!({"type": "cost-state"}))).unwrap();
}

#[test]
fn a_chat_stopped_by_its_limit_shows_as_unread_with_the_reason_and_moves_with_the_default() {
    let mut r = three_accounts();
    agent(&r, "B4", 40, "thinking");
    hit_the_limit(&r, "B4");
    let t = tile(&r.deck.tick(T0), "B4");
    assert_eq!((t.status, t.status_label.as_str()), (Status::Done, "Limit erreicht"));
    assert_eq!(state_on_disk(&r, "B4").unwrap()["status"], "thinking", "die Datei gehört den Hooks");

    r.deck.set_default_account("a2").unwrap();
    r.deck.tick(T0 + 1.0);
    r.deck.tick(T0 + SETTLE_S + 1.0);
    assert_eq!(killed(&r), vec![40], "genau dafür wechselt man das Konto");
    let args = r.last_claude_args();
    assert_eq!(&args[..2], ["--resume", SID]);
    let nudge = deck_core::account_rules::after_limit_prompt(r.deck.lang);
    assert_eq!(args.last().map(String::as_str), Some(nudge), "am Limit stehengeblieben: er macht von selbst weiter");
    assert!(r.deck.acc.waits.reason("B4").is_none());

    // Unter dem neuen Konto steht claude an der Eingabezeile: idle, ohne den alten Fehler.
    r.procs.alive.lock().unwrap().clear();
    shell_at(&r, "B4", 41, T0 + SETTLE_S + 3.0);
    let t = tile(&r.deck.tick(T0 + SETTLE_S + 4.0), "B4");
    assert_eq!((t.status, t.status_label.as_str()), (Status::Idle, "idle"));
    let st = state_on_disk(&r, "B4").unwrap();
    assert_eq!((st["status"].as_str(), st["session_id"].as_str(), st.get("stop_error")), (Some("idle"), Some(SID), None));
}

#[test]
fn a_chat_stopped_by_its_limit_moves_when_it_is_pinned_to_another_account() {
    let mut r = three_accounts();
    agent(&r, "B4", 40, "running");
    hit_the_limit(&r, "B4");
    r.deck.tick(T0);
    r.deck.set_agent_account("B4", Some("a3")).unwrap();
    r.deck.tick(T0 + 1.0);
    r.deck.tick(T0 + SETTLE_S + 1.0);
    assert_eq!(killed(&r), vec![40]);
    assert_eq!(r.deck.store.slot_accounts.get("B4"), Some(&entry("a3", true, None)));
}

/// Der Chat hat geantwortet (`stop_reason`), danach meldet ein Unteragent weiter Arbeit.
fn answered(r: &Rig, slot: &str, stop_reason: &str) {
    let prompt = json!({"type": "user", "isSidechain": false, "message": {"role": "user", "content": "Zwischenstand"}});
    let reply = json!({"type": "assistant", "isSidechain": false, "message": {"role": "assistant", "stop_reason": stop_reason, "content": [{"type": "text", "text": "Läuft noch"}]}});
    fs::write(r.deck.paths.app_dir.join(format!("{slot}.jsonl")), format!("{prompt}\n{reply}\n")).unwrap();
}

#[test]
fn a_subagent_does_not_hold_a_chat_on_a_full_account() {
    let mut r = three_accounts();
    agent(&r, "B4", 40, "running");
    answered(&r, "B4", "end_turn");
    r.deck.services.test_usage.insert(MAIN.into(), full(100));
    r.deck.services.test_usage.insert("a2".into(), full(40));
    r.deck.services.test_usage.insert("a3".into(), full(85));
    r.deck.tick(T0);
    assert!(killed(&r).is_empty(), "eine eben gestellte Frage stünde noch nicht im Transcript");
    r.deck.tick(T0 + SETTLE_S + 0.1);
    assert_eq!(killed(&r), vec![40]);
    let args = r.last_claude_args();
    assert_eq!(&args[..2], ["--resume", SID]);
    let nudge = deck_core::account_rules::after_helpers_prompt(r.deck.lang);
    assert_eq!(args.last().map(String::as_str), Some(nudge), "auf die Meldung der Unteragenten wartete er sonst vergeblich");
    assert_eq!(r.deck.store.slot_accounts.get("B4"), Some(&entry("a2", false, None)));
}

#[test]
fn a_chat_working_itself_or_on_an_account_with_room_still_finishes_first() {
    let mut r = three_accounts();
    agent(&r, "B4", 40, "running");
    answered(&r, "B4", "tool_use");
    agent(&r, "B5", 41, "waiting");
    answered(&r, "B5", "end_turn");
    r.deck.services.test_usage.insert(MAIN.into(), full(100));
    r.deck.services.test_usage.insert("a2".into(), full(40));
    r.deck.tick(T0);
    r.deck.tick(T0 + 10.0);
    assert!(killed(&r).is_empty(), "der Chat selbst arbeitet, der andere wartet auf eine Freigabe");

    let mut r = three_accounts();
    agent(&r, "B4", 40, "running");
    answered(&r, "B4", "end_turn");
    r.deck.services.test_usage.insert(MAIN.into(), full(60));
    r.deck.tick(T0);
    r.deck.set_default_account("a2").unwrap();
    r.deck.tick(T0 + 1.0);
    r.deck.tick(T0 + 10.0);
    assert!(killed(&r).is_empty(), "das Konto hat Luft: der Unteragent darf fertig werden");
    assert_eq!(r.deck.acc.waits.reason("B4"), Some(MoveWait::Working));
}

#[test]
fn a_new_prompt_after_the_limit_makes_the_agent_busy_again() {
    let mut r = three_accounts();
    agent(&r, "B4", 40, "thinking");
    hit_the_limit(&r, "B4");
    let transcript = r.deck.paths.app_dir.join("B4.jsonl");
    r.state("B4", json!({"slot": "B4", "status": "thinking", "ts": T0 - 1.0, "session_id": SID, "transcript": transcript.to_string_lossy()}));
    r.deck.set_default_account("a2").unwrap();
    let t = tile(&r.deck.tick(T0), "B4");
    assert_eq!((t.status, t.status_label.as_str()), (Status::Thinking, "nach Antwort → Privat"));
    assert!(killed(&r).is_empty());
}

#[test]
fn looking_at_a_chat_the_deck_itself_found_finished_marks_it_read() {
    let mut r = three_accounts();
    agent(&r, "B4", 40, "thinking");
    hit_the_limit(&r, "B4");
    r.deck.tick(T0);
    r.deck.mark_read_at("B4", T0 + 1.0);
    assert_eq!(state_on_disk(&r, "B4").unwrap()["status"], "idle");
    assert_eq!(tile(&r.deck.tick(T0 + 2.0), "B4").status, Status::Idle);

    // Kam inzwischen eine neue Meldung, gehört sie einer neuen Frage und bleibt.
    agent(&r, "B5", 41, "thinking");
    hit_the_limit(&r, "B5");
    r.deck.tick(T0 + 3.0);
    r.state("B5", json!({"slot": "B5", "status": "thinking", "ts": T0 + 3.5, "session_id": SID}));
    r.deck.mark_read_at("B5", T0 + 4.0);
    assert_eq!(state_on_disk(&r, "B5").unwrap()["status"], "thinking");
}

#[test]
fn a_waiting_move_knows_its_reason_and_switch_now_moves_at_once_keeping_the_slot() {
    let mut r = three_accounts();
    agent(&r, "B4", 40, "running");
    r.deck.store.tickets.insert("B4".into(), "X-1".into());
    r.deck.store.effort.insert("B4".into(), "ultracode".into());
    r.deck.store.order.insert("B".into(), vec!["B4".into()]);
    r.deck.slot_mode.insert("B4".into(), 2);
    r.deck.tick(T0);
    assert!(!r.deck.can_move_now("B4") && r.deck.move_agent_now("B4", T0).is_err(), "kein Umzug fällig");

    r.deck.set_default_account("a2").unwrap();
    let t = tile(&r.deck.tick(T0 + 1.0), "B4");
    assert!(t.account.unwrap().after_answer && killed(&r).is_empty());
    assert_eq!(r.deck.acc.waits.reason("B4"), Some(MoveWait::Working));
    assert!(r.deck.can_move_now("B4"));
    r.deck.tick(T0 + 1.4);
    assert_eq!(r.deck.acc.waits.reason("B4"), Some(MoveWait::Working), "derselbe Grund, keine zweite Zeile");

    r.deck.move_agent_now("B4", T0 + 2.0).unwrap();
    assert_eq!(killed(&r), vec![40], "sofort, obwohl er arbeitet");
    assert_eq!(launches(&r).len(), 1);
    assert_eq!(&r.last_claude_args()[..2], ["--resume", SID]);
    assert_eq!(r.last_spec()["config_dir"], json!(dir_of(&r, "a2").to_string_lossy()));
    assert_eq!(r.deck.store.slot_accounts.get("B4"), Some(&entry("a2", false, None)));
    assert!(r.deck.acc.waits.reason("B4").is_none() && !r.deck.can_move_now("B4"));
    assert!(r.deck.move_agent_now("B4", T0 + 2.1).is_err(), "er wechselt schon");

    // Kein Absturz, kein zweiter Start, und der Status der abgebrochenen Antwort bleibt nicht stehen.
    r.procs.alive.lock().unwrap().clear();
    assert_eq!(tile(&r.deck.tick(T0 + 2.5), "B4").status_label, "wechselt zu Privat");
    shell_at(&r, "B4", 41, T0 + 3.0);
    let t = tile(&r.deck.tick(T0 + 4.0), "B4");
    assert_eq!((t.status, t.account.unwrap().moving_to), (Status::Idle, None));
    let st = state_on_disk(&r, "B4").unwrap();
    assert_eq!((st["status"].as_str(), st["session_id"].as_str(), st["activity"].as_str()), (Some("idle"), Some(SID), Some("")));
    assert!(r.deck.resumes.is_empty() && launches(&r).len() == 1);
    assert_eq!(r.deck.store.tickets.get("B4").map(String::as_str), Some("X-1"));
    assert_eq!(r.deck.store.effort.get("B4").map(String::as_str), Some("ultracode"));
    assert_eq!(r.deck.store.order.get("B"), Some(&vec!["B4".to_string()]));
    assert_eq!(r.deck.slot_mode.get("B4"), Some(&2));
}

#[test]
fn switch_now_also_ends_an_open_question_but_never_goes_to_a_signed_out_account() {
    let mut r = three_accounts();
    agent(&r, "B4", 40, "waiting");
    r.deck.tick(T0);
    r.deck.set_default_account("a2").unwrap();
    r.deck.tick(T0 + 1.0);
    assert_eq!(r.deck.acc.waits.reason("B4"), Some(MoveWait::Asking));
    r.accounts.sign_out_dir(&dir_of(&r, "a2"));
    r.deck.tick(T0 + 4.0);
    assert_eq!(r.deck.acc.waits.reason("B4"), Some(MoveWait::SignedOut), "der Grund wechselt: neue Zeile");
    assert!(!r.deck.can_move_now("B4") && r.deck.move_agent_now("B4", T0 + 4.0).is_err());
    assert!(killed(&r).is_empty());
    r.accounts.sign_in_dir(&dir_of(&r, "a2"), "b@example.org");
    r.deck.tick(T0 + 7.0);
    r.deck.move_agent_now("B4", T0 + 7.5).unwrap();
    assert_eq!(killed(&r), vec![40]);

    // Das Ziel geht zurück: nichts wartet mehr.
    agent(&r, "B5", 50, "thinking");
    r.deck.tick(T0 + 8.0);
    assert_eq!(r.deck.acc.waits.reason("B5"), Some(MoveWait::Working));
    r.deck.set_agent_account("B5", Some(MAIN)).unwrap();
    r.deck.tick(T0 + 9.0);
    assert_eq!(r.deck.acc.waits.reason("B5"), None);
}

/// Bis zur neuen Shell umziehen; `children` = was in ihr läuft.
fn landed(children: &[u32]) -> Rig {
    let mut r = three_accounts();
    agent(&r, "B4", 40, "idle");
    r.deck.tick(T0);
    r.deck.set_default_account("a2").unwrap();
    r.deck.tick(T0 + 1.0);
    r.deck.tick(T0 + SETTLE_S + 1.0);
    r.procs.alive.lock().unwrap().clear();
    shell_at(&r, "B4", 41, T0 + SETTLE_S + 3.0);
    let list = children.iter().map(|pid| ProcessInfo { pid: *pid, parent_pid: 41, exe: "claude.exe".into(), start: None }).collect();
    *r.procs.listed.lock().unwrap() = Some(list);
    r.deck.tick(T0 + SETTLE_S + 4.0);
    r
}

#[test]
fn a_resume_that_dies_at_once_is_said_once_and_leaves_the_slot_under_the_target_account() {
    let mut r = landed(&[]);
    assert_eq!(r.deck.acc.failed_resumes, 0, "erst nach der Frist: claude braucht einen Moment");
    let v = r.deck.tick(T0 + SETTLE_S + 5.0 + LANDED_CHECK_S);
    r.deck.tick(T0 + SETTLE_S + 6.0 + LANDED_CHECK_S);
    assert_eq!(r.deck.acc.failed_resumes, 1, "einmal");
    let t = tile(&v, "B4");
    assert_eq!(t.status_label, "Fortsetzen gescheitert", "auf der Kachel, nicht nur im Protokoll");
    assert_eq!((t.status, t.account.unwrap().id.as_str()), (Status::Idle, "a2"), "die Shell steht unter dem Zielkonto am Prompt");
    assert_eq!(killed(&r), vec![40]);
    assert_eq!(launches(&r).len(), 1, "kein Hin und Her");

    let mut ok = landed(&[77]);
    ok.deck.tick(T0 + SETTLE_S + 5.0 + LANDED_CHECK_S);
    assert_eq!(ok.deck.acc.failed_resumes, 0);
}

#[test]
fn an_agent_resting_on_the_right_shelf_keeps_its_account_until_it_is_back() {
    let mut r = three_accounts();
    agent(&r, "B4", 40, "idle");
    r.deck.acc.resting.insert("B4".into());
    r.deck.tick(T0);
    r.deck.set_default_account("a2").unwrap();
    r.deck.tick(T0 + 1.0);
    assert!(killed(&r).is_empty() && launches(&r).is_empty(), "kein neues Fenster für einen Chat, der nur liegt");
    assert_eq!(r.deck.acc.waits.reason("B4"), Some(MoveWait::Resting));
    assert!(!r.deck.can_move_now("B4"));

    r.deck.acc.resting.clear();
    r.deck.tick(T0 + 2.0);
    r.deck.tick(T0 + SETTLE_S + 2.0);
    assert_eq!(killed(&r), vec![40], "zurück im Raster folgt er dem Standard");
}
