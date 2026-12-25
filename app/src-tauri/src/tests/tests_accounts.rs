//! Mehrere Konten (`accounts.rs`, `account_moves.rs`) gegen Attrappen: kein Test legt
//! einen echten Konto-Ordner an, öffnet ein Fenster oder beendet einen Prozess.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::Ordering;

use deck_core::account_settle::SETTLE_S;
use deck_core::accounts::{self, MAIN, SlotAccount};
use deck_core::claude::usage::{Limit, UsageSnapshot};
use deck_core::crash_resume::{LAUNCH_WAIT_S, RESUME_DELAY_S};
use deck_core::view::{DeckView, TileView};
use deck_core::wsl::{AgentEnv, Wsl};
use serde_json::{Value, json};

use crate::tests::{Rig, rig};

const SID: &str = "f9cc922b-c282-46f1-afa7-97d71d17b0b9";
const T0: f64 = 5_000.0;

pub(crate) fn dir_of(r: &Rig, id: &str) -> PathBuf {
    accounts::dir_for(&r.deck.paths.app_dir, id)
}

/// Hauptkonto plus „Privat“ (a2) und „Arbeit“ (a3), alle angemeldet, Block B offen.
pub(crate) fn three_accounts() -> Rig {
    let mut r = rig();
    r.accounts.sign_in_dir(&r.deck.paths.claude_dir(), "a@example.org");
    for (id, label, mail) in [("a2", "Privat", "b@example.org"), ("a3", "Arbeit", "c@example.org")] {
        let dir = dir_of(&r, id);
        accounts::add(&mut r.deck.store.settings, id, label, &dir);
        r.accounts.sign_in_dir(&dir, mail);
    }
    r.wt_block("B", "Repos");
    r
}

/// Ein Agent mit einem Gespräch (Session samt Transcript), der gerade nichts tut.
pub(crate) fn agent(r: &Rig, slot: &str, pid: u32, status: &str) {
    let transcript = r.deck.paths.app_dir.join(format!("{slot}.jsonl"));
    fs::write(&transcript, "{}\n").unwrap();
    r.wt_agent(slot, pid);
    r.state(slot, json!({"slot": slot, "status": status, "ts": T0 - 10.0, "session_id": SID, "effort": "high", "mode": "plan",
        "cwd": "Z:/gibt-es-nicht", "transcript": transcript.to_string_lossy()}));
}

/// Die neue Shell eines Slots, gestartet zur Unix-Zeit `start` (anders als `Rig::wt_agent`,
/// dessen Shells alle zur Zeit 0 starten).
pub(crate) fn shell_at(r: &Rig, slot: &str, pid: u32, start: f64) {
    let created = ((start + 11_644_473_600.0) * 1e7) as i64;
    fs::write(r.deck.paths.state_dir.join(format!("{slot}.wtpid")), json!({"pid": pid, "created": created, "slot": slot}).to_string()).unwrap();
    r.procs.alive.lock().unwrap().insert(pid, created as u64);
}

pub(crate) fn tile(v: &DeckView, slot: &str) -> TileView {
    v.blocks.iter().flat_map(|b| b.tiles.iter()).find(|t| t.slot == slot).cloned().unwrap_or_else(|| panic!("keine Kachel {slot}"))
}

pub(crate) fn launches(r: &Rig) -> Vec<Vec<String>> {
    r.launcher.0.lock().unwrap().clone()
}

pub(crate) fn killed(r: &Rig) -> Vec<u32> {
    r.procs.killed.lock().unwrap().clone()
}

pub(crate) fn entry(account: &str, pinned: bool, pin_to: Option<&str>) -> SlotAccount {
    SlotAccount { account: account.into(), pinned, pin_to: pin_to.map(String::from) }
}

pub(crate) fn state_on_disk(r: &Rig, slot: &str) -> Option<Value> {
    deck_core::paths::load_json(&deck_core::paths::state_path(&r.deck.paths.state_dir, slot))
}

pub(crate) fn full(session: i64) -> UsageSnapshot {
    let session = Limit { kind: "session".into(), group: "session".into(), label: "Session".into(), percent: Some(session), ..Limit::default() };
    UsageSnapshot { state: "ok".into(), limits: vec![session], ..UsageSnapshot::default() }
}

#[test]
fn with_one_account_nothing_changes_for_agents_or_the_panel() {
    let mut r = rig();
    r.wt_block("B", "Repos");
    r.wt_agent("B1", 40);
    r.deck.create_agent("B", T0);
    let spec = r.last_spec();
    assert!(spec.get("config_dir").is_none() && spec.get("account").is_none(), "{spec}");
    assert!(r.deck.store.slot_accounts.is_empty());
    let v = r.deck.tick(T0);
    assert!(v.accounts.is_empty() && v.account_notice.is_none());
    assert_eq!(tile(&v, "B1").account, None);
    let s = r.deck.settings_view();
    assert_eq!(s.accounts.iter().map(|a| (a.id.as_str(), a.label.as_str(), a.is_default)).collect::<Vec<_>>(), [(MAIN, "Konto 1", true)]);
    assert!(r.accounts.repaired.lock().unwrap().is_empty(), "ohne weiteres Konto kein Ordner angefasst");
}

#[test]
fn adding_an_account_creates_its_folder_opens_the_login_window_and_waits_for_the_sign_in() {
    let mut r = rig();
    r.wt_block("B", "Repos");
    let id = r.deck.add_account().unwrap();
    assert_eq!(id, "a2");
    assert_eq!(*r.accounts.created.lock().unwrap(), vec![dir_of(&r, "a2")]);
    assert_eq!(r.deck.store.settings["accounts"], json!([{"id": "a2", "label": "Konto 2", "dir": dir_of(&r, "a2").to_string_lossy()}]));
    let login = launches(&r).pop().unwrap();
    assert_eq!(&login[..4], ["wt.exe", "-w", "new", "new-tab"], "ein eigenes, sichtbares Fenster");
    assert!(login.iter().any(|a| a.ends_with("wt_login.ps1")), "{login:?}");
    let spec = r.last_spec();
    assert_eq!(spec["config_dir"], json!(dir_of(&r, "a2").to_string_lossy()));

    let v = r.deck.tick(T0);
    assert_eq!(v.accounts.iter().map(|a| (a.id.as_str(), a.signed_in)).collect::<Vec<_>>(), [(MAIN, false), ("a2", false)]);
    assert!(r.deck.accounts_changed() && !r.deck.accounts_changed(), "das Einstellungsfenster erfährt jede Änderung einmal");
    assert!(r.deck.set_default_account("a2").is_err(), "nicht angemeldet: kann nicht Standard werden");
    r.deck.set_default_account(MAIN).unwrap();

    r.accounts.sign_in_dir(&dir_of(&r, "a2"), "b@example.org");
    let v = r.deck.tick(T0 + 3.0);
    assert!(v.accounts[1].signed_in);
    assert!(r.deck.accounts_changed(), "Anmeldung durch: neuer Stand für das Einstellungsfenster");
    assert_eq!(v.accounts[1].mail.as_deref(), Some("b@example.org"));
    r.deck.set_default_account("a2").unwrap();
    assert_eq!(r.deck.store.settings["default_account"], "a2");

    // „Anmelden“ öffnet das Fenster noch einmal; für das Hauptkonto ohne eigenen Ordner.
    r.deck.sign_in_account("a2").unwrap();
    assert_eq!(r.last_spec()["config_dir"], json!(dir_of(&r, "a2").to_string_lossy()));
    r.deck.sign_in_account(MAIN).unwrap();
    assert!(r.last_spec().get("config_dir").is_none());
    assert!(r.deck.sign_in_account("a9").is_err());
}

#[test]
fn a_new_agent_starts_under_the_default_account_with_its_config_dir_in_the_spec() {
    let mut r = three_accounts();
    r.deck.create_agent("B", T0);
    let spec = r.last_spec();
    assert_eq!(spec["account"], "Konto 1", "mehrere Konten: der Name geht mit");
    assert!(spec.get("config_dir").is_none(), "das Hauptkonto setzt keinen Ordner");
    assert!(!r.deck.store.slot_accounts.contains_key("B1"));
    r.wt_agent("B1", 40);

    r.deck.set_default_account("a2").unwrap();
    r.deck.create_agent("B", T0 + 1.0);
    let spec = r.last_spec();
    assert_eq!(spec["config_dir"], json!(dir_of(&r, "a2").to_string_lossy()));
    assert_eq!(spec["account"], "Privat");
    assert_eq!(r.deck.store.slot_accounts.get("B2"), Some(&entry("a2", false, None)));
    assert_eq!(r.accounts.repaired.lock().unwrap().last(), Some(&dir_of(&r, "a2")), "vor dem Start nachgepflegt");
    // Der Eintrag überlebt einen Neustart des Decks.
    let again = deck_core::bind_store::BindStore::load(&r.deck.paths.app_dir);
    assert_eq!(again.slot_accounts.get("B2"), Some(&entry("a2", false, None)));
}

#[test]
fn a_moving_agent_keeps_the_model_and_effort_it_runs_with() {
    let mut r = three_accounts();
    agent(&r, "B4", 40, "idle");
    let live = json!({"model": "Fable 5.2", "model_id": "claude-fable-5-2", "effort": "xhigh", "ts": T0 - 5.0});
    fs::write(deck_core::paths::live_path(&r.deck.paths.state_dir, "B4"), live.to_string()).unwrap();
    r.desk.set_input_idle(3600.0);
    r.deck.tick(T0);
    r.deck.set_default_account("a2").unwrap();
    r.deck.tick(T0 + 1.0);
    r.deck.tick(T0 + SETTLE_S + 1.0);
    let args = r.last_claude_args();
    assert!(args.windows(2).any(|w| w == ["--model", "claude-fable-5-2"]), "nicht das Modell neuer Agenten: {args:?}");
    assert!(args.windows(2).any(|w| w == ["--effort", "xhigh"]), "statusLine vor dem Hook-Wert high: {args:?}");
}

#[test]
fn changing_the_default_moves_an_idle_agent_and_keeps_everything_that_hangs_on_its_slot() {
    let mut r = three_accounts();
    agent(&r, "B4", 40, "idle");
    r.deck.store.tickets.insert("B4".into(), "X-1".into());
    r.deck.store.effort.insert("B4".into(), "ultracode".into());
    r.deck.store.order.insert("B".into(), vec!["B4".into()]);
    r.deck.slot_mode.insert("B4".into(), 2);
    r.desk.set_input_idle(3600.0);
    let v = r.deck.tick(T0);
    let a = tile(&v, "B4").account.unwrap();
    assert_eq!((a.id.as_str(), a.label.as_str(), a.index, a.pinned, a.moving_to), (MAIN, "Konto 1", 0, false, None));

    r.deck.set_default_account("a2").unwrap();
    r.deck.tick(T0 + 1.0);
    let v = r.deck.tick(T0 + SETTLE_S + 1.0);
    assert_eq!(tile(&v, "B4").status_label, "wechselt zu Privat");
    assert_eq!(killed(&r), vec![40], "die alte Shell endet");
    let l = launches(&r);
    assert_eq!(l.len(), 1);
    assert!(l[0].contains(&"deck-B4".to_string()), "im selben Slot: {:?}", l[0]);
    let spec = r.last_spec();
    assert_eq!(spec["config_dir"], json!(dir_of(&r, "a2").to_string_lossy()));
    assert_eq!(spec["account"], "Privat");
    let args = r.last_claude_args();
    assert_eq!(&args[..2], ["--resume", SID]);
    assert!(args.windows(2).any(|w| w == ["--effort", "high"]) && args.windows(2).any(|w| w == ["--permission-mode", "plan"]), "{args:?}");
    assert_eq!(args.last().map(String::as_str), Some("plan"), "kein Anstoß als Prompt: {args:?}");
    assert_eq!(r.deck.store.slot_accounts.get("B4"), Some(&entry("a2", false, None)));

    // Die Lücke ohne Shell: die Kachel bleibt stehen, und niemand hält das für einen Absturz.
    r.procs.alive.lock().unwrap().clear();
    let v = r.deck.tick(T0 + SETTLE_S + 2.0);
    let t = tile(&v, "B4");
    assert_eq!(t.status_label, "wechselt zu Privat");
    assert_eq!(t.account.unwrap().id, "a2");
    assert!(r.deck.resumes.is_empty());

    // Die neue Shell meldet sich: fertig. Die Zustandsdatei ist älter als sie und bleibt.
    shell_at(&r, "B4", 41, T0 + SETTLE_S + 3.0);
    let v = r.deck.tick(T0 + SETTLE_S + 4.0);
    let t = tile(&v, "B4");
    assert_eq!((t.status_label.as_str(), t.account.unwrap().moving_to), ("idle", None));
    assert!(r.deck.acc.moves.is_empty());
    let st = state_on_disk(&r, "B4").expect("Zustandsdatei überlebt den Umzug");
    assert_eq!(st["session_id"], SID);
    assert!(st["ts"].as_f64().unwrap() >= T0 + SETTLE_S + 3.0, "frisch gestempelt, sonst gälte sie als geerbt");
    r.deck.tick(T0 + SETTLE_S + 5.0);
    assert_eq!(state_on_disk(&r, "B4").unwrap()["session_id"], SID, "auch im nächsten Takt");
    assert_eq!(r.deck.store.tickets.get("B4").map(String::as_str), Some("X-1"));
    assert_eq!(r.deck.store.effort.get("B4").map(String::as_str), Some("ultracode"));
    assert_eq!(r.deck.store.order.get("B"), Some(&vec!["B4".to_string()]));
    assert_eq!(r.deck.slot_mode.get("B4"), Some(&2));

    r.deck.tick(T0 + SETTLE_S + 10.0 + RESUME_DELAY_S);
    assert_eq!(launches(&r).len(), 1, "kein zweiter Start, kein Fortsetzen wie nach einem Absturz");
    assert_eq!(killed(&r), vec![40]);
}

#[test]
fn the_deliberate_end_of_the_old_shell_is_never_judged_as_a_crash() {
    let mut r = three_accounts();
    agent(&r, "B4", 40, "idle");
    r.desk.set_input_idle(3600.0);
    r.deck.tick(T0);
    r.deck.set_default_account("a2").unwrap();
    r.deck.tick(T0 + 1.0);
    r.deck.tick(T0 + SETTLE_S + 1.0);
    // Der Takt sieht die tote Shell, bevor der Arbeiter ihre PID-Datei gelöscht hat.
    r.wt_agent("B4", 40);
    r.procs.alive.lock().unwrap().clear();
    r.deck.tick(T0 + SETTLE_S + 2.0);
    r.deck.tick(T0 + SETTLE_S + 3.0 + RESUME_DELAY_S);
    assert!(r.deck.resumes.is_empty());
    assert_eq!(launches(&r).len(), 1, "nur der Start des Umzugs");
}

#[test]
fn a_working_agent_moves_after_its_answer_and_not_at_all_if_the_default_goes_back_first() {
    let mut r = three_accounts();
    agent(&r, "B4", 40, "running");
    r.deck.tick(T0);
    r.deck.set_default_account("a2").unwrap();
    r.deck.tick(T0 + 1.0);
    let v = r.deck.tick(T0 + SETTLE_S + 1.0);
    let t = tile(&v, "B4");
    assert_eq!(t.status_label, "nach Antwort → Privat");
    let a = t.account.unwrap();
    assert!(a.after_answer && a.moving_to.as_deref() == Some("Privat"));
    assert!(killed(&r).is_empty() && launches(&r).is_empty(), "mitten in der Antwort wird nichts beendet");

    // Auch vor einer Rückfrage nicht.
    r.state("B4", json!({"slot": "B4", "status": "waiting", "ts": T0 + SETTLE_S + 1.5, "session_id": SID}));
    assert_eq!(tile(&r.deck.tick(T0 + SETTLE_S + 2.0), "B4").status_label, "nach Antwort → Privat");
    assert!(killed(&r).is_empty());

    // Der Standard geht zurück, bevor der Umzug lief: es passiert nichts.
    r.deck.set_default_account(MAIN).unwrap();
    let v = r.deck.tick(T0 + SETTLE_S + 3.0);
    assert_eq!((tile(&v, "B4").status_label.as_str(), tile(&v, "B4").account.unwrap().moving_to), ("Rückfrage", None));
    r.state("B4", json!({"slot": "B4", "status": "done", "ts": T0 + SETTLE_S + 3.5, "session_id": SID, "prompt": "Hallo"}));
    r.deck.tick(T0 + SETTLE_S + 4.0);
    assert!(killed(&r).is_empty() && launches(&r).is_empty());

    // Wieder auf das andere Konto: jetzt ist die Antwort zu Ende, er zieht um.
    r.deck.set_default_account("a2").unwrap();
    r.deck.tick(T0 + SETTLE_S + 5.0);
    r.deck.tick(T0 + 2.0 * SETTLE_S + 5.0);
    assert_eq!(killed(&r), vec![40]);
    assert_eq!(&r.last_claude_args()[..2], ["--resume", SID]);
}

#[test]
fn a_pinned_agent_ignores_the_default_and_moves_only_when_its_pin_changes() {
    let mut r = three_accounts();
    agent(&r, "B1", 40, "idle");
    agent(&r, "B2", 41, "idle");
    r.deck.tick(T0);
    r.deck.set_agent_account("B1", Some(MAIN)).unwrap();
    assert_eq!(r.deck.store.slot_accounts.get("B1"), Some(&entry(MAIN, true, None)));
    r.deck.set_default_account("a2").unwrap();
    r.deck.tick(T0 + 1.0);
    let v = r.deck.tick(T0 + SETTLE_S + 1.0);
    r.deck.tick(T0 + SETTLE_S + 1.4);
    assert_eq!(killed(&r), vec![41], "nur der, der dem Standard folgt");
    let pinned = tile(&v, "B1").account.unwrap();
    assert!(pinned.pinned && pinned.moving_to.is_none());
    assert_eq!(r.deck.account_menu("B1").iter().filter(|row| row.2).map(|row| row.1.clone()).collect::<Vec<_>>(), [Some(MAIN.to_string())]);

    // Festlegen auf ein anderes Konto zieht ihn dorthin, die Festlegung bleibt.
    r.deck.set_agent_account("B1", Some("a3")).unwrap();
    assert_eq!(r.deck.store.slot_accounts.get("B1"), Some(&entry(MAIN, true, Some("a3"))));
    r.deck.tick(T0 + SETTLE_S + 2.0);
    r.deck.tick(T0 + 2.0 * SETTLE_S + 2.0);
    assert_eq!(killed(&r), vec![41, 40]);
    assert_eq!(r.last_spec()["config_dir"], json!(dir_of(&r, "a3").to_string_lossy()));
    assert_eq!(r.deck.store.slot_accounts.get("B1"), Some(&entry("a3", true, None)));

    // „Folgt Standard“: nach dem Umzug weiter auf a2.
    r.procs.alive.lock().unwrap().clear();
    shell_at(&r, "B1", 50, T0 + 2.0 * SETTLE_S + 3.0);
    r.deck.tick(T0 + 2.0 * SETTLE_S + 4.0);
    r.deck.set_agent_account("B1", None).unwrap();
    assert_eq!(r.deck.store.slot_accounts.get("B1"), Some(&entry("a3", false, None)));
    r.deck.tick(T0 + 2.0 * SETTLE_S + 5.0);
    r.deck.tick(T0 + 3.0 * SETTLE_S + 5.0);
    assert_eq!(killed(&r), vec![41, 40, 50]);
    assert_eq!(r.deck.store.slot_accounts.get("B1"), Some(&entry("a2", false, None)));

    assert!(r.deck.set_agent_account("B9", Some("a2")).is_err(), "kein offener Agent");
    assert!(r.deck.set_agent_account("B2", Some("weg")).is_err(), "kein solches Konto");
}

#[test]
fn an_agent_without_a_conversation_is_simply_restarted_fresh() {
    let mut r = three_accounts();
    r.wt_agent("B4", 40);
    // Eben gestartet: die Session-ID steht schon da, ein Transcript gibt es noch nicht.
    r.state("B4", json!({"slot": "B4", "status": "idle", "ts": T0 - 10.0, "session_id": SID, "transcript": "Z:/fehlt/noch.jsonl"}));
    r.deck.put("model", json!("opus[1m]"));
    r.deck.tick(T0);
    r.deck.set_default_account("a3").unwrap();
    r.deck.tick(T0 + 1.0);
    r.deck.tick(T0 + SETTLE_S + 1.0);
    assert_eq!(killed(&r), vec![40]);
    assert_eq!(r.last_claude_args(), ["--model", "opus[1m]"], "ohne --resume");
    assert_eq!(r.last_spec()["account"], "Arbeit");
    // Seine alte Zustandsdatei gehört dem beendeten claude: sie verfällt wie bei jedem neuen.
    r.procs.alive.lock().unwrap().clear();
    shell_at(&r, "B4", 41, T0 + SETTLE_S + 3.0);
    r.deck.tick(T0 + SETTLE_S + 4.0);
    assert_eq!(state_on_disk(&r, "B4"), None);
}

#[test]
fn an_agent_that_cannot_be_ended_stays_under_its_account_and_is_not_hammered() {
    let mut r = three_accounts();
    agent(&r, "B4", 40, "idle");
    r.deck.tick(T0);
    r.procs.refuse_kill.store(true, Ordering::SeqCst);
    r.deck.set_default_account("a2").unwrap();
    r.deck.tick(T0 + 1.0);
    r.deck.tick(T0 + SETTLE_S + 1.0);
    let v = r.deck.tick(T0 + SETTLE_S + 1.4);
    assert!(launches(&r).is_empty(), "ohne beendete Shell kein neues Fenster");
    assert!(!r.deck.store.slot_accounts.contains_key("B4"), "der Eintrag gilt wieder wie vorher");
    assert_eq!(tile(&v, "B4").account.unwrap().id, MAIN);
    assert!(r.deck.acc.moves.is_empty());
    // Kein neuer Versuch in jedem Takt.
    r.procs.refuse_kill.store(false, Ordering::SeqCst);
    r.deck.tick(T0 + SETTLE_S + 2.0);
    assert!(killed(&r).is_empty());
    r.deck.tick(T0 + SETTLE_S + 70.0);
    assert_eq!(killed(&r), vec![40], "nach der Pause der nächste Versuch");
}

#[test]
fn an_agent_whose_shell_ended_but_left_a_child_behind_still_moves() {
    let mut r = three_accounts();
    agent(&r, "B4", 40, "idle");
    r.deck.tick(T0);
    r.procs.kill_partly.store(true, Ordering::SeqCst);
    r.deck.set_default_account("a2").unwrap();
    r.deck.tick(T0 + 1.0);
    r.deck.tick(T0 + SETTLE_S + 1.0);
    assert_eq!(launches(&r).len(), 1, "die alte Shell ist weg: das neue Fenster startet");
    assert_eq!(r.last_spec()["account"], "Privat");
    shell_at(&r, "B4", 41, T0 + SETTLE_S + 2.0);
    r.deck.tick(T0 + SETTLE_S + 3.0);
    assert!(r.deck.acc.moves.is_empty());
    assert_eq!(r.deck.store.slot_accounts.get("B4").map(|e| e.account.as_str()), Some("a2"));
}

#[test]
fn a_move_whose_window_never_shows_up_is_tried_once_more_and_then_given_up() {
    let mut r = three_accounts();
    agent(&r, "B4", 40, "idle");
    r.deck.tick(T0);
    r.deck.set_default_account("a2").unwrap();
    r.deck.tick(T0 + 1.0);
    r.deck.tick(T0 + SETTLE_S + 1.0);
    r.procs.alive.lock().unwrap().clear();
    r.deck.tick(T0 + SETTLE_S + 2.0);
    assert_eq!(launches(&r).len(), 1);
    r.deck.tick(T0 + SETTLE_S + 2.0 + LAUNCH_WAIT_S);
    assert_eq!(launches(&r).len(), 2, "zweiter Versuch");
    assert!(launches(&r)[1].iter().any(|a| a == "deck-B4"), "im selben Slot, sonst verlöre er Festlegung und Konto");
    assert_eq!(r.last_spec()["account"], "Privat");
    r.deck.tick(T0 + SETTLE_S + 3.0 + 2.0 * LAUNCH_WAIT_S);
    r.deck.tick(T0 + SETTLE_S + 4.0 + 3.0 * LAUNCH_WAIT_S);
    assert_eq!(launches(&r).len(), 2);
    assert!(r.deck.acc.moves.is_empty(), "aufgegeben");
}

#[test]
fn a_move_waits_until_the_target_account_is_signed_in() {
    let mut r = three_accounts();
    agent(&r, "B4", 40, "idle");
    r.deck.tick(T0);
    r.deck.set_default_account("a2").unwrap();
    r.accounts.sign_out_dir(&dir_of(&r, "a2"));
    r.deck.tick(T0 + 3.0);
    r.deck.tick(T0 + 6.0);
    assert!(killed(&r).is_empty(), "unter einem abgemeldeten Konto startete er in die Anmeldung");
    r.accounts.sign_in_dir(&dir_of(&r, "a2"), "b@example.org");
    r.deck.tick(T0 + 9.0);
    assert_eq!(killed(&r), vec![40]);
}

#[test]
fn a_crashed_agent_is_resumed_under_the_account_it_ran_under() {
    let mut r = three_accounts();
    agent(&r, "B4", 40, "running");
    r.deck.store.set_slot_account("B4", Some(entry("a3", true, None)));
    r.deck.tick(T0);
    r.desk.set_input_idle(3600.0);
    r.procs.alive.lock().unwrap().clear();
    r.deck.tick(T0 + 1.0);
    r.deck.tick(T0 + 1.0 + RESUME_DELAY_S);
    assert_eq!(launches(&r).len(), 1);
    let spec = r.last_spec();
    assert_eq!(spec["config_dir"], json!(dir_of(&r, "a3").to_string_lossy()));
    assert_eq!(spec["account"], "Arbeit");
    assert_eq!(&r.last_claude_args()[..2], ["--resume", SID]);
    assert_eq!(r.deck.store.slot_accounts.get("B4"), Some(&entry("a3", true, None)), "der Eintrag übersteht das Fortsetzen");
}

#[test]
fn closing_an_agent_forgets_its_account_entry() {
    let mut r = three_accounts();
    agent(&r, "B4", 40, "idle");
    r.deck.store.set_slot_account("B4", Some(entry("a2", true, None)));
    r.deck.close_agent("B4");
    assert!(!r.deck.store.slot_accounts.contains_key("B4"));
    assert_eq!(deck_core::bind_store::BindStore::load(&r.deck.paths.app_dir).slot_accounts.len(), 0);
}

#[test]
fn closing_an_agent_right_after_its_move_does_not_bring_it_back() {
    let mut r = three_accounts();
    agent(&r, "B4", 40, "idle");
    r.deck.tick(T0);
    r.deck.set_default_account("a2").unwrap();
    r.deck.tick(T0 + 1.0);
    r.deck.tick(T0 + SETTLE_S + 1.0);
    r.procs.alive.lock().unwrap().clear();
    shell_at(&r, "B4", 41, T0 + SETTLE_S + 2.0);
    // Geschlossen, bevor der nächste Takt den Umzug abgehakt hat.
    r.deck.close_agent("B4");
    assert_eq!(killed(&r), vec![40, 41]);
    r.procs.alive.lock().unwrap().clear();
    r.deck.tick(T0 + SETTLE_S + 3.0);
    r.deck.tick(T0 + SETTLE_S + 3.0 + LAUNCH_WAIT_S);
    r.deck.tick(T0 + SETTLE_S + 4.0 + 2.0 * LAUNCH_WAIT_S);
    assert_eq!(launches(&r).len(), 1, "kein zweiter Versuch für einen geschlossenen Agenten");
    assert!(r.deck.acc.moves.is_empty() && !r.deck.store.slot_accounts.contains_key("B4"));
}

#[test]
fn an_account_is_only_removed_when_nothing_depends_on_it_and_pins_to_it_dissolve() {
    let mut r = three_accounts();
    agent(&r, "B1", 40, "idle");
    agent(&r, "B2", 41, "idle");
    r.deck.store.set_slot_account("B1", Some(entry("a3", true, None)));
    r.deck.store.set_slot_account("B2", Some(entry(MAIN, true, Some("a2"))));
    r.deck.store.set_slot_account("Z9", Some(entry("a2", true, None)));
    assert!(r.deck.remove_account(MAIN).is_err(), "das Hauptkonto bleibt");
    assert!(r.deck.remove_account("a3").is_err(), "B1 läuft darunter");
    r.deck.set_default_account("a2").unwrap();
    assert!(r.deck.remove_account("a2").is_err(), "das Standardkonto");
    r.deck.set_default_account(MAIN).unwrap();
    assert!(r.accounts.removed.lock().unwrap().is_empty());

    r.accounts.refuse_remove.store(true, Ordering::SeqCst);
    assert!(r.deck.remove_account("a2").is_err());
    assert_eq!(r.deck.account_list().len(), 3, "Ordner nicht entfernt: der Eintrag bleibt für den nächsten Versuch");
    r.accounts.refuse_remove.store(false, Ordering::SeqCst);

    r.deck.remove_account("a2").unwrap();
    assert_eq!(*r.accounts.removed.lock().unwrap(), vec![dir_of(&r, "a2")]);
    assert_eq!(r.deck.account_list().iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), [MAIN, "a3"]);
    assert!(!r.deck.store.slot_accounts.contains_key("B2"), "die Festlegung auf a2 ist gelöst: folgt wieder dem Standard");
    assert!(!r.deck.store.slot_accounts.contains_key("Z9"), "Eintrag eines längst geschlossenen Slots");
    assert_eq!(r.deck.store.slot_accounts.get("B1"), Some(&entry("a3", true, None)));
    assert!(r.deck.remove_account("a2").is_err(), "gibt es nicht mehr");
}

#[test]
fn a_removed_default_falls_back_to_the_main_account() {
    let mut r = three_accounts();
    agent(&r, "B4", 40, "idle");
    r.deck.store.set_slot_account("B4", Some(entry("a2", false, None)));
    // Von Hand aus der Datei genommen, obwohl es der Standard war und ein Agent darunter lief.
    r.deck.store.settings.insert("default_account".into(), json!("a2"));
    accounts::remove(&mut r.deck.store.settings, "a2");
    let v = r.deck.tick(T0);
    assert_eq!(v.accounts.iter().filter(|a| a.is_default).map(|a| a.id.as_str()).collect::<Vec<_>>(), [MAIN]);
    let a = tile(&v, "B4").account.unwrap();
    assert_eq!((a.id.as_str(), a.moving_to), (MAIN, None), "zählt als Hauptkonto, kein Umzug");
    assert!(killed(&r).is_empty());
}

#[test]
fn a_name_is_at_most_eight_characters_and_the_main_account_can_be_named_too() {
    let mut r = three_accounts();
    r.deck.rename_account("a2", "  Zuhause ").unwrap();
    r.deck.rename_account(MAIN, "Büro").unwrap();
    assert_eq!(r.deck.account_list().iter().map(|a| a.label.as_str()).collect::<Vec<_>>(), ["Büro", "Zuhause", "Arbeit"]);
    assert!(r.deck.rename_account("a2", "neun Zeic").is_err());
    assert!(r.deck.rename_account("a2", "  ").is_err());
    assert!(r.deck.rename_account("a9", "x").is_err());
    assert_eq!(r.deck.account_list()[1].label, "Zuhause");
}

#[test]
fn the_bar_shows_the_default_accounts_usage() {
    let mut r = three_accounts();
    r.deck.services.test_usage.insert(MAIN.into(), full(60));
    r.deck.services.test_usage.insert("a2".into(), full(40));
    r.deck.services.test_usage.insert("a3".into(), full(15));
    let v = r.deck.tick(T0);
    assert_eq!(v.usage.as_ref().unwrap().primary[0].percent, Some(60.0));
    assert_eq!(v.account_notice, None);
    assert_eq!(v.accounts.iter().map(|a| a.usage.as_ref().unwrap().primary[0].percent).collect::<Vec<_>>(), [Some(60.0), Some(40.0), Some(15.0)]);
    assert_eq!(r.deck.default_account(&r.deck.account_list()), MAIN, "unter dem Limit bleibt der Standard");

    r.deck.set_default_account("a3").unwrap();
    let v = r.deck.tick(T0 + 1.0);
    assert_eq!(v.usage.as_ref().unwrap().primary[0].percent, Some(15.0), "die Leiste folgt dem Standardkonto");
    assert_eq!(v.account_notice, None);
}

#[test]
fn the_deck_switches_the_default_by_itself_once() {
    let mut r = three_accounts();
    r.deck.services.test_usage.insert(MAIN.into(), full(98));
    r.deck.services.test_usage.insert("a2".into(), full(40));
    r.deck.services.test_usage.insert("a3".into(), full(85));

    let v = r.deck.tick(T0);
    assert_eq!(r.deck.store.settings["default_account"], "a2", "kurz vor voll, auf das Konto mit Luft (a3 hat zu wenig)");
    assert_eq!(v.account_notice, None, "der neue Standard hat Luft");
    assert!(v.accounts[1].is_default);

    // Von Hand zurück auf das volle Konto: das Deck wechselt nicht noch einmal.
    r.deck.services.test_usage.insert(MAIN.into(), full(100));
    r.deck.set_default_account(MAIN).unwrap();
    let v = r.deck.tick(T0 + 1.0);
    assert!(!r.deck.store.settings.contains_key("default_account"));
    let n = v.account_notice.unwrap();
    assert_eq!((n.text.as_str(), n.target_id.as_deref(), n.target_label.as_deref()), ("Limit von Konto 1 erreicht.", Some("a2"), Some("Privat")), "aber der Hinweis steht da");
}

#[test]
fn with_agents_in_wsl_there_is_only_the_main_account() {
    let mut r = three_accounts();
    agent(&r, "B4", 40, "idle");
    r.deck.store.settings.insert("default_account".into(), json!("a2"));
    r.deck.env = AgentEnv::Wsl(Wsl::new("Ubuntu", "/home/dev", "/mnt/"));
    let v = r.deck.tick(T0);
    assert!(v.accounts.is_empty() && tile(&v, "B4").account.is_none());
    assert!(r.deck.settings_view().accounts.is_empty());
    assert!(killed(&r).is_empty(), "kein Umzug");
    for refused in [r.deck.set_default_account("a2"), r.deck.set_agent_account("B4", Some("a2")), r.deck.sign_in_account("a2"), r.deck.rename_account("a2", "x"), r.deck.remove_account("a3")] {
        assert_eq!(refused.unwrap_err(), "Mehrere Konten gibt es nur mit Agenten unter Windows.");
    }
    assert!(r.deck.add_account().is_err());
    assert!(r.accounts.created.lock().unwrap().is_empty() && launches(&r).is_empty());
}
