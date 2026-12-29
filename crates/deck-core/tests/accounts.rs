//! Mehrere Konten: Modell in den Einstellungen, Läuft/Ziel/Umzug, Limit und Vorschlag,
//! Start-Spec mit Konfigurationsordner, Ansicht.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use deck_core::account_limit::AutoMemo;
use deck_core::claude::usage_live::{Live, Window};
use deck_core::account_rules::{after_move, agent_account, fresh, resumable_session, turn_over, with_pin, without_pin_to};
use deck_core::accounts::{self, Account, MAIN, SlotAccount};
use deck_core::accounts_view::{AccountInfo, AccountsInput};
use deck_core::claude::usage::{Limit, UsageSnapshot};
use deck_core::i18n::Lang;
use deck_core::reserve::{Recipe, Reserve, fits};
use deck_core::view::Status;
use deck_core::wt_spec::{LaunchAccount, decode_spec, launch_spec, launch_spec_for, login_argv, login_spec};
use serde_json::{Map, Value, json};

const NOW: f64 = 1_794_180_000.0;
const SID: &str = "f9cc922b-c282-46f1-afa7-97d71d17b0b9";

fn settings(v: Value) -> Map<String, Value> {
    v.as_object().unwrap().clone()
}

fn three() -> Vec<Account> {
    let s = settings(json!({"accounts": [
        {"id": "a2", "label": "Privat", "dir": "C:\\app\\accounts\\a2"},
        {"id": "a3", "label": "Arbeit", "dir": "C:\\app\\accounts\\a3"},
    ]}));
    accounts::list(&s, Path::new("C:\\home\\.claude"), Lang::German)
}

fn entry(account: &str, pinned: bool, pin_to: Option<&str>) -> SlotAccount {
    SlotAccount { account: account.into(), pinned, pin_to: pin_to.map(String::from) }
}

fn snap(session: Option<i64>, week: Option<i64>, session_reset: Option<&str>) -> UsageSnapshot {
    let lim = |kind: &str, group: &str, p: Option<i64>, reset: Option<&str>| Limit {
        kind: kind.into(),
        group: group.into(),
        label: kind.into(),
        percent: p,
        resets_at: reset.map(String::from),
        ..Limit::default()
    };
    UsageSnapshot { state: "ok".into(), limits: vec![lim("session", "session", session, session_reset), lim("weekly_all", "weekly", week, None)], ..UsageSnapshot::default() }
}

#[test]
fn the_main_account_is_implicit_and_first_and_broken_entries_are_dropped() {
    let s = settings(json!({"accounts": [
        {"id": "main", "label": "Arbeit"},
        {"id": "a2", "label": "Privat", "dir": "C:\\x\\a2"},
        {"id": "a2", "label": "doppelt", "dir": "C:\\x\\zwei"},
        {"id": "../weg", "label": "Pfad", "dir": "C:\\x"},
        {"id": "a4", "label": "ohne Ordner"},
        {"id": "a5", "dir": "C:\\x\\a5"},
        "kein Objekt",
    ]}));
    let list = accounts::list(&s, Path::new("C:\\home\\.claude"), Lang::German);
    assert_eq!(list.iter().map(|a| (a.id.as_str(), a.label.as_str())).collect::<Vec<_>>(), [("main", "Arbeit"), ("a2", "Privat"), ("a5", "Konto 3")]);
    assert_eq!(list[0].dir, PathBuf::from("C:\\home\\.claude"));
    assert!(accounts::several(&list));

    let alone = accounts::list(&Map::new(), Path::new("C:\\home\\.claude"), Lang::English);
    assert_eq!(alone.len(), 1);
    assert_eq!(alone[0].label, "Account 1");
    assert!(!accounts::several(&alone));
}

#[test]
fn the_default_is_main_when_missing_or_pointing_at_a_removed_account() {
    let list = three();
    assert_eq!(accounts::default_id(&Map::new(), &list), MAIN);
    assert_eq!(accounts::default_id(&settings(json!({"default_account": "a3"})), &list), "a3");
    assert_eq!(accounts::default_id(&settings(json!({"default_account": "weg"})), &list), MAIN);
    assert_eq!(accounts::default_id(&settings(json!({"default_account": 7})), &list), MAIN);
}

#[test]
fn adding_renaming_and_removing_keeps_foreign_keys_and_never_removes_main() {
    let mut s = settings(json!({"dock_edge": "left", "accounts": [{"id": "a2", "label": "Privat", "dir": "C:\\x\\a2", "fremd": 1}]}));
    assert_eq!(accounts::next_id(&s), "a3");
    accounts::add(&mut s, "a3", "Konto 3", Path::new("C:\\x\\a3"));
    accounts::rename(&mut s, "a2", "Zuhause");
    accounts::rename(&mut s, MAIN, "Arbeit");
    assert_eq!(s["accounts"][0], json!({"id": "main", "label": "Arbeit"}), "das Hauptkonto trägt nur seinen Namen");
    assert_eq!(s["accounts"][1], json!({"id": "a2", "label": "Zuhause", "dir": "C:\\x\\a2", "fremd": 1}));
    assert!(!accounts::remove(&mut s, MAIN));
    assert!(accounts::remove(&mut s, "a2"));
    assert!(!accounts::remove(&mut s, "a2"));
    assert_eq!(s["dock_edge"], "left");
    assert_eq!(accounts::next_id(&s), "a2", "eine frei gewordene Id wird wieder vergeben");

    accounts::set_default(&mut s, "a3");
    assert_eq!(s["default_account"], "a3");
    accounts::set_default(&mut s, MAIN);
    assert!(!s.contains_key("default_account"), "das Hauptkonto ist der fehlende Schlüssel");
}

#[test]
fn the_refusal_to_remove_an_account_in_use_counts_one_agent_in_the_singular() {
    assert_eq!(accounts::in_use_text("Labor", 1, Lang::German), "Unter Labor läuft noch 1 offener Agent.");
    assert_eq!(accounts::in_use_text("Labor", 3, Lang::German), "Unter Labor laufen noch 3 offene Agenten.");
    assert_eq!(accounts::in_use_text("Lab", 1, Lang::English), "1 open agent still runs under Lab.");
    assert_eq!(accounts::in_use_text("Lab", 2, Lang::English), "2 open agents still run under Lab.");
}

#[test]
fn a_label_is_trimmed_not_empty_at_most_eight_characters_and_free_of_control_characters() {
    assert_eq!(accounts::clean_label("  Privat ", Lang::German).unwrap(), "Privat");
    assert_eq!(accounts::clean_label("Zuhäuser", Lang::German).unwrap(), "Zuhäuser", "acht Zeichen, nicht Bytes");
    assert!(accounts::clean_label("   ", Lang::German).is_err());
    assert!(accounts::clean_label("neun Zeic", Lang::German).is_err());
    assert!(accounts::clean_label("a\x1b[1m", Lang::English).is_err());
}

#[test]
fn an_inherited_config_dir_inside_the_accounts_folder_is_recognised() {
    let app = Path::new("C:\\Users\\name\\AppData\\Local\\claude-agent-deck");
    assert!(accounts::is_account_dir(Path::new("c:/users/name/appdata/local/claude-agent-deck/accounts/a2/"), app));
    assert!(!accounts::is_account_dir(Path::new("C:\\Users\\name\\.claude"), app));
    assert!(!accounts::is_account_dir(&app.join("accounts"), app));
    assert_eq!(accounts::dir_for(app, "a2"), app.join("accounts").join("a2"));
}

#[test]
fn an_inherited_config_dir_of_a_worker_is_recognised_too() {
    let app = Path::new("C:\\Users\\name\\AppData\\Local\\claude-agent-deck");
    assert!(accounts::is_account_dir(Path::new("c:/users/name/appdata/local/claude-agent-deck/slots/server-deck-installieren/"), app));
    assert!(!accounts::is_account_dir(&app.join("slots"), app));
    assert!(!accounts::is_account_dir(&app.join("slots-alt").join("a2"), app));
}

#[test]
fn an_agent_follows_the_default_unless_it_is_pinned() {
    let list = three();
    let a = agent_account(None, "a2", &list);
    assert_eq!((a.running.as_str(), a.target.as_str(), a.pinned), (MAIN, "a2", false));
    assert!(a.moving(), "läuft unter main, soll unter a2 laufen");

    let pinned = agent_account(Some(&entry("a3", true, None)), "a2", &list);
    assert_eq!((pinned.running.as_str(), pinned.target.as_str(), pinned.pinned), ("a3", "a3", true));
    assert!(!pinned.moving(), "festgelegt: der Standard zählt nicht");

    let waiting = agent_account(Some(&entry("a2", true, Some("a3"))), "a2", &list);
    assert_eq!((waiting.running.as_str(), waiting.target.as_str()), ("a2", "a3"));
    assert!(waiting.moving(), "eben festgelegt, der Umzug steht noch aus");

    // Der Standard geht zurück, bevor der Umzug lief: nichts mehr zu tun.
    assert!(!agent_account(None, MAIN, &list).moving());
}

#[test]
fn a_removed_account_counts_as_main_for_running_target_and_pin() {
    let list = three();
    let gone = agent_account(Some(&entry("weg", false, None)), "auch-weg", &list);
    assert_eq!((gone.running.as_str(), gone.target.as_str()), (MAIN, MAIN));
    let pin = agent_account(Some(&entry("a2", true, Some("weg"))), "a3", &list);
    assert_eq!(pin.target, MAIN);
    assert!(pin.pinned && pin.moving());
}

#[test]
fn a_move_only_runs_when_the_turn_is_over() {
    for (status, over) in [
        (Status::Idle, true),
        (Status::Done, true),
        (Status::None, true),
        (Status::Thinking, false),
        (Status::Waiting, false),
        (Status::Lost, false),
    ] {
        assert_eq!(turn_over(status), over, "{status:?}");
    }
}

#[test]
fn a_session_is_only_resumed_once_something_was_said_in_it() {
    let st = |v: Value| v.as_object().unwrap().clone();
    let with = st(json!({"session_id": SID, "transcript": "C:\\t\\a.jsonl"}));
    assert_eq!(resumable_session(Some(&with), |p| p == "C:\\t\\a.jsonl").as_deref(), Some(SID));
    assert_eq!(resumable_session(Some(&with), |_| false), None, "frisch gestartet: noch kein Transcript");
    // Meldung eines älteren Hooks ohne Transcript-Pfad: die gestellte Frage entscheidet.
    assert_eq!(resumable_session(Some(&st(json!({"session_id": SID, "prompt": "Hallo"}))), |_| false).as_deref(), Some(SID));
    assert_eq!(resumable_session(Some(&st(json!({"session_id": SID}))), |_| true), None);
    assert_eq!(resumable_session(Some(&st(json!({"session_id": "keine-uuid; rm", "prompt": "x"}))), |_| true), None);
    assert_eq!(resumable_session(None, |_| true), None);
}

#[test]
fn the_slot_entry_disappears_when_it_says_nothing_beyond_the_default() {
    assert_eq!(fresh(MAIN), None);
    assert_eq!(fresh("a2"), Some(entry("a2", false, None)));
    assert_eq!(with_pin(None, Some(MAIN)), Some(entry(MAIN, true, None)));
    assert_eq!(with_pin(None, Some("a2")), Some(entry(MAIN, true, Some("a2"))), "läuft noch unter main");
    assert_eq!(with_pin(Some(&entry("a2", true, Some("a3"))), None), Some(entry("a2", false, None)));
    assert_eq!(with_pin(Some(&entry(MAIN, true, None)), None), None);
    assert_eq!(after_move(Some(&entry(MAIN, true, Some("a2"))), "a2"), Some(entry("a2", true, None)), "die Festlegung übersteht den Umzug");
    assert_eq!(after_move(Some(&entry("a2", false, None)), MAIN), None);
    assert_eq!(without_pin_to(&entry(MAIN, true, Some("a2")), "a2"), None, "Festlegung auf ein entferntes Konto gelöst");
    assert_eq!(without_pin_to(&entry("a3", true, None), "a2"), Some(entry("a3", true, None)));
    let json = serde_json::to_value(entry("a2", true, None)).unwrap();
    assert_eq!(json, json!({"account": "a2", "pinned": true}));
    assert_eq!(serde_json::from_value::<SlotAccount>(json!({"account": "a2"})).unwrap(), entry("a2", false, None));
}

fn live(session: i64) -> Live {
    Live { ts: NOW - 5.0, session: Some(Window { percent: session, resets_at: None }), week: None }
}

#[test]
fn an_account_is_due_shortly_before_full_and_shows_full_only_at_one_hundred() {
    let mut v = View::new("a2");
    v.info.get_mut("a2").unwrap().usage = Some(snap(Some(98), Some(30), None));
    assert_eq!(v.input().due_ids(NOW), ["main", "a2"]);
    assert!(!v.input().full("a2", NOW), "98 % ist fällig, aber noch nicht voll");
    v.info.get_mut("a2").unwrap().usage = Some(snap(Some(98), Some(30), Some("2020-01-01T00:00:00Z")));
    assert_eq!(v.input().due_ids(NOW), ["main"], "hinter dem Reset zählt die alte Zahl nicht");
}

#[test]
fn the_figure_from_the_last_answer_beats_an_older_poll() {
    let mut v = View::new("a2");
    v.info.get_mut("a2").unwrap().live = Some(live(99));
    assert!(v.input().due_ids(NOW).contains(&"a2"), "der Poller sagt 12 %, die letzte Antwort 99 %");
    v.info.get_mut(MAIN).unwrap().live = Some(live(40));
    assert!(!v.input().due_ids(NOW).contains(&"main"));
}

#[test]
fn the_target_needs_room_and_no_account_with_room_means_no_switch() {
    let mut v = View::new(MAIN);
    assert_eq!(v.input().target(NOW), Some("a2"), "a3 ist nicht angemeldet");
    v.info.get_mut("a2").unwrap().usage = Some(snap(Some(80), Some(30), None));
    assert_eq!(v.input().target(NOW), None, "80 % im 5-Stunden-Fenster ist zu wenig Luft");
}

#[test]
fn the_deck_switches_by_itself_once_per_full_account() {
    let mut memo = AutoMemo::default();
    assert_eq!(memo.switch("main", &[], Some("a2")), None, "nicht voll: kein Wechsel");
    assert_eq!(memo.switch("main", &["main"], None), None, "voll, aber kein Ausweg");
    assert_eq!(memo.switch("main", &["main"], Some("a2")), Some("a2"));
    // Von Hand zurück auf das volle Konto: das Deck wechselt nicht noch einmal.
    assert_eq!(memo.switch("main", &["main"], Some("a2")), None);
    // Es hatte wieder Luft und läuft erneut voll: dann wieder einmal.
    assert_eq!(memo.switch("main", &[], Some("a2")), None);
    assert_eq!(memo.switch("main", &["main"], Some("a2")), Some("a2"));
    // Auch das zweite Konto läuft voll: weiter zum nächsten.
    assert_eq!(memo.switch("a2", &["main", "a2"], Some("a3")), Some("a3"));
}

#[test]
fn the_launch_spec_carries_the_config_dir_and_the_label_only_when_there_is_something_to_set() {
    let argv = vec!["--model".to_string(), "opus[1m]".to_string()];
    let plain = decode_spec(&launch_spec("A1", "C:\\state", &argv)).unwrap();
    assert_eq!(plain, json!({"slot": "A1", "state": "C:\\state", "args": ["--model", "opus[1m]"]}), "ohne Konto wie bisher");

    let main = LaunchAccount { id: MAIN.into(), config_dir: None, label: Some("Arbeit".into()) };
    let spec = decode_spec(&launch_spec_for("A1", "C:\\state", &argv, Some(&main))).unwrap();
    assert_eq!(spec["account"], "Arbeit");
    assert!(spec.get("config_dir").is_none(), "das Hauptkonto setzt keinen Ordner");

    let other = LaunchAccount { id: "a2".into(), config_dir: Some("C:\\Users\\Müller\\accounts\\a2".into()), label: Some("Privat".into()) };
    let spec = decode_spec(&launch_spec_for("A1", "C:\\state", &argv, Some(&other))).unwrap();
    assert_eq!(spec["config_dir"], "C:\\Users\\Müller\\accounts\\a2");
    assert_eq!(spec["account"], "Privat");
}

#[test]
fn the_login_window_is_a_new_terminal_window_whose_title_never_carries_the_free_label() {
    let spec = login_spec(Some("C:\\app\\accounts\\a2"), "a;b", false);
    assert_eq!(decode_spec(&spec).unwrap(), json!({"account": "a;b", "lang": "de", "config_dir": "C:\\app\\accounts\\a2"}));
    assert!(decode_spec(&login_spec(None, "Arbeit", true)).unwrap().get("config_dir").is_none());
    let argv = login_argv("wt.exe", "pwsh.exe", "C:\\app\\wt_login.ps1", &spec, "a2", "C:\\home");
    assert_eq!(&argv[..4], ["wt.exe", "-w", "new", "new-tab"]);
    assert!(argv.contains(&"Claude a2".to_string()));
    assert!(!argv.iter().any(|a| a.contains(';')), "kein Trenner für wt.exe: {argv:?}");
    assert_eq!(argv.last(), Some(&spec));
}

#[test]
fn a_reserve_of_another_account_is_never_handed_out() {
    let recipe = |account: Option<LaunchAccount>| Recipe { win: "B".into(), folder: "C:\\Repos".into(), argv: Vec::new(), scheme: None, wsl: None, account };
    let a2 = LaunchAccount { id: "a2".into(), config_dir: Some("C:\\x\\a2".into()), label: Some("Privat".into()) };
    let reserve = Reserve { slot: "B7".into(), recipe: recipe(None), since: 0.0, ready: true, spoiled: false };
    assert!(fits(Some(&reserve), &recipe(None)));
    assert!(!fits(Some(&reserve), &recipe(Some(a2.clone()))), "Reserve des Hauptkontos, gefragt ist a2");
    let other = Reserve { recipe: recipe(Some(a2.clone())), ..reserve.clone() };
    assert!(fits(Some(&other), &recipe(Some(a2))));
    assert!(!fits(Some(&other), &recipe(None)));
    // Eine Datei von vor den Konten bleibt eine Reserve des Hauptkontos.
    let old: Reserve = serde_json::from_value(json!({"slot": "B7", "recipe": {"win": "B", "folder": "C:\\Repos", "argv": [], "scheme": null}, "since": 0.0, "ready": true})).unwrap();
    assert_eq!(old, reserve);
    assert!(serde_json::to_value(&reserve).unwrap()["recipe"].get("account").is_none());
}

struct View {
    list: Vec<Account>,
    slots: BTreeMap<String, SlotAccount>,
    info: HashMap<String, AccountInfo>,
    in_flight: HashMap<String, String>,
    default: String,
}

static NONE_ON_SERVER: BTreeMap<String, String> = BTreeMap::new();

impl View {
    fn new(default: &str) -> View {
        let info = |mail: &str, usage: UsageSnapshot| AccountInfo { signed_in: true, mail: Some(mail.into()), usage: Some(usage), live: None, model_hits: Vec::new() };
        let mut m = HashMap::new();
        m.insert(MAIN.to_string(), info("a@example.org", snap(Some(100), Some(61), None)));
        m.insert("a2".to_string(), info("b@example.org", snap(Some(12), Some(30), None)));
        m.insert("a3".to_string(), AccountInfo::default());
        View { list: three(), slots: BTreeMap::new(), info: m, in_flight: HashMap::new(), default: default.into() }
    }

    fn input(&self) -> AccountsInput<'_> {
        AccountsInput { accounts: &self.list, default: &self.default, slots: &self.slots, info: &self.info, in_flight: &self.in_flight, on_server: &NONE_ON_SERVER }
    }
}

#[test]
fn the_tile_says_where_the_agent_is_going_and_when() {
    let mut v = View::new("a2");
    v.slots.insert("B2".into(), entry("a2", false, None));
    v.slots.insert("B3".into(), entry(MAIN, true, None));
    let (t, text) = v.input().tile("B1", Status::Thinking, NOW, Lang::German);
    assert_eq!((t.id.as_str(), t.label.as_str(), t.index, t.pinned), (MAIN, "Konto 1", 0, false));
    assert_eq!(t.moving_to.as_deref(), Some("Privat"));
    assert!(t.after_answer && t.full, "er denkt noch, und sein Konto ist voll");
    assert_eq!(text.as_deref(), Some("nach Antwort → Privat"));

    let (t, text) = v.input().tile("B1", Status::Done, NOW, Lang::English);
    assert!(!t.after_answer);
    assert_eq!(text.as_deref(), Some("switching to Privat"));

    let (t, text) = v.input().tile("B2", Status::Thinking, NOW, Lang::German);
    assert_eq!((t.id.as_str(), t.index, t.moving_to, t.full), ("a2", 1, None, false));
    assert_eq!(text, None, "schon am Ziel: der gewöhnliche Status bleibt");

    let (t, _) = v.input().tile("B3", Status::Idle, NOW, Lang::German);
    assert!(t.pinned && t.moving_to.is_none(), "festgelegt auf main, der Standard a2 zählt nicht");

    // Das Fenster geht gerade neu auf: der Eintrag nennt schon das Ziel.
    v.slots.insert("B1".into(), entry("a2", false, None));
    v.in_flight.insert("B1".into(), "a2".into());
    let (t, text) = v.input().tile("B1", Status::Idle, NOW, Lang::German);
    assert_eq!((t.id.as_str(), t.moving_to.as_deref(), t.after_answer), ("a2", Some("Privat"), false));
    assert_eq!(text.as_deref(), Some("wechselt zu Privat"));
}

#[test]
fn the_account_list_counts_open_agents_and_shows_usage_only_when_signed_in() {
    let mut v = View::new(MAIN);
    v.slots.insert("B2".into(), entry("a2", true, None));
    v.slots.insert("Z9".into(), entry("a2", false, None));
    let alive = ["B1".to_string(), "B2".to_string(), "B3".to_string()];
    let views = v.input().views(&alive, NOW, Lang::German);
    assert_eq!(views.iter().map(|a| (a.id.as_str(), a.index, a.agents, a.is_default)).collect::<Vec<_>>(), [("main", 0, 2, true), ("a2", 1, 1, false), ("a3", 2, 0, false)]);
    assert_eq!(views[1].mail.as_deref(), Some("b@example.org"));
    assert_eq!(views[1].usage.as_ref().unwrap().primary[0].percent, Some(12.0));
    assert!(!views[2].signed_in && views[2].usage.is_none() && views[2].mail.is_none());
}

#[test]
fn a_full_default_account_gives_a_notice_with_the_way_out() {
    let v = View::new(MAIN);
    let n = v.input().notice(NOW, Lang::German).unwrap();
    assert_eq!(n.text, "Limit von Konto 1 erreicht.");
    assert_eq!((n.target_id.as_deref(), n.target_label.as_deref()), (Some("a2"), Some("Privat")), "a3 ist nicht angemeldet");
    assert_eq!(v.input().due_ids(NOW), ["main"]);

    let ok = View::new("a2");
    assert_eq!(ok.input().notice(NOW, Lang::German), None, "der Standard hat Luft");

    let mut stuck = View::new(MAIN);
    stuck.info.get_mut("a2").unwrap().usage = Some(snap(Some(3), Some(100), None));
    let n = stuck.input().notice(NOW, Lang::English).unwrap();
    assert_eq!(n.text, "Konto 1 has reached its limit, no other account is free.");
    assert_eq!(n.target_id, None);
}

#[test]
fn the_tile_menu_ticks_the_current_choice() {
    let mut v = View::new("a2");
    let rows = v.input().menu("B1", Lang::German);
    assert_eq!(rows[0], ("Folgt Standard".to_string(), None, true));
    assert_eq!(rows.iter().map(|r| r.0.as_str()).collect::<Vec<_>>(), ["Folgt Standard", "Konto 1", "Privat", "Arbeit"]);
    v.slots.insert("B1".into(), entry(MAIN, true, Some("a3")));
    let rows = v.input().menu("B1", Lang::English);
    assert_eq!(rows[0], ("Follows default".to_string(), None, false));
    assert_eq!(rows.iter().filter(|r| r.2).map(|r| r.1.clone()).collect::<Vec<_>>(), [Some("a3".to_string())]);
}

#[test]
fn the_deck_itself_asks_under_the_default_account_unless_that_is_full_or_signed_out() {
    let mut v = View::new("a2");
    assert_eq!(v.input().service_account(NOW), "a2");
    v.default = MAIN.into();
    assert_eq!(v.input().service_account(NOW), "a2", "Standard voll: das erste freie Konto");
    v.default = "a3".into();
    assert_eq!(v.input().service_account(NOW), "a2", "Standard nicht angemeldet: das erste freie Konto");
    v.info.get_mut("a2").unwrap().usage = Some(snap(Some(100), Some(30), None));
    assert_eq!(v.input().service_account(NOW), "a3", "keins frei: es bleibt beim Standard");
    v.info.insert(MAIN.to_string(), AccountInfo::default());
    assert_eq!(v.input().service_account(NOW), MAIN, "das Hauptkonto gilt auch ohne Anmeldedatei");
}
