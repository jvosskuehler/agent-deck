//! Mehrere Claude-Konten auf dem Server: Ordner, Wechsel, Aufräumen.
#![cfg(unix)]

mod server_support;

use std::path::PathBuf;
use std::time::Duration;

use deck_core::remote::accounts::{LoginState, ServerAccount};
use deck_core::remote::proto::{ToDeck, ToServer};
use server_support::accounts::*;
use server_support::*;

#[test]
fn a_new_server_gets_a_folder_for_every_account_and_asks_only_for_missing_sign_ins() {
    let b = server();
    let mut f = Feed::open(&b, start(&b));
    f.send(ToServer::Accounts { accounts: three() });
    use LoginState::{Missing, SignedIn};
    f.until("Stand", |m| states(m) == [("main", SignedIn), ("zwei", Missing), ("drei", Missing)]);
    let own = folder(&b, "zwei");
    assert_eq!(std::fs::read_link(own.join("skills")).unwrap(), b.home().join(".claude/skills"));
    assert_eq!(std::fs::read_link(own.join("projects")).unwrap(), b.home().join(".claude/projects"));
    assert_eq!(std::fs::read_link(own.join("rules")).unwrap(), b.home().join(".claude/rules"));
    assert!(!own.join(".credentials.json").exists());
    assert!(!std::fs::read_to_string(own.join(".claude.json")).unwrap().contains("eins"), "die Anmeldung geht nie mit");
    assert!(!folder(&b, "eins").exists(), "~/.claude ist schon das Hauptkonto");

    browser(&b, &["zwei", "drei"]);
    let (code, text) = login(&b, &three(), "");
    assert_eq!(code, 0, "{text}");
    assert!(text.contains("Konto 1 von 2: ZWEI (zwei@example.org)") && text.contains("Konto 2 von 2: DREI"), "{text}");
    let all = std::fs::read_to_string(b.home().join("logins.txt")).unwrap();
    assert_eq!(all.lines().count(), 2, "das Angemeldete wird übersprungen: {all}");
    f.until("ohne Nachfrage bemerkt", |m| states(m) == [("main", SignedIn), ("zwei", SignedIn), ("drei", SignedIn)]);
}

#[test]
fn the_only_account_uses_whoever_is_signed_in_there() {
    let b = server();
    let mut f = Feed::open(&b, start(&b));
    f.send(ToServer::Accounts { accounts: vec![account("main", "chef"), account("zwei", "zwei")] });
    f.until("Stand", |m| states(m).contains(&("main", LoginState::Missing)));
    let only = ServerAccount { only: true, ..account("main", "chef") };
    f.send(ToServer::Accounts { accounts: vec![only.clone()] });
    f.until("nur noch eins", |m| states(m) == [("main", LoginState::SignedIn)]);
    let _win = b.attach(&as_account(&b, only, 0, &[]));
    f.until("Konto", |m| matches!(m, ToDeck::Live { sessions } if sessions.iter().any(|s| s.account.as_deref() == Some("main"))));
    wait("läuft", || b.runs().len() == 1);
    assert_eq!(b.runs()[0][..2], ["konto=main", "wer=eins"]);
}

#[test]
fn a_restart_that_was_cut_off_waits_for_the_old_claude_first() {
    let b = signed_in();
    let mut win = b.attach(&as_account(&b, account("main", "eins"), 0, &[]));
    wait("läuft", || b.runs().len() == 1 && reported(&b, SID));
    gone(&mut win);
    // So bleibt es liegen, wenn die Verbindung zwischen Beenden und Neustart abreißt.
    let pid: u32 = b.runs()[0][2].strip_prefix("pid=").unwrap().parse().unwrap();
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
    let started: u64 = stat[stat.rfind(')').unwrap() + 2..].split(' ').nth(19).unwrap().parse().unwrap();
    std::fs::write(b.home().join("stur"), "").unwrap();
    let old = b.home().join(".local/share/agent-deck/sessions/d1-A1-1/stopping.json");
    std::fs::write(&old, format!("[[{pid},{started}]]")).unwrap();
    b.tmux(&["kill-session", "-t", "=d1-A1-1"]);
    let _win = b.attach(&as_account(&b, account("zwei", "zwei"), 5, &["--resume", SID]));
    wait("neu gestartet", || b.runs().len() == 2);
    assert!(!alive(&b.runs()[0]) && !old.exists());
}

#[test]
fn a_deck_that_does_not_know_the_account_yet_changes_nothing_about_it() {
    let b = signed_in();
    let mut win = b.attach(&as_account(&b, account("zwei", "zwei"), 0, &[]));
    wait("läuft", || b.runs().len() == 1 && reported(&b, SID));
    b.tmux(&["kill-server"]);
    exit_code(&mut win);
    let mut win = b.attach(&b.spec("d1-A1-1", &["--resume", SID]));
    wait("wieder da", || b.runs().len() == 2);
    assert_eq!(b.runs()[1][..2], ["konto=zwei", "wer=zwei"]);
    b.tmux(&["kill-server"]);
    exit_code(&mut win);
    // Nur die Id: den Rest weiß der Server aus der Liste des Laptops.
    let mut f = Feed::open(&b, start(&b));
    f.send(ToServer::Accounts { accounts: three() });
    f.until("Stand", |m| !states(m).is_empty());
    let _win = b.attach(&as_account(&b, ServerAccount { id: "drei".into(), ..Default::default() }, 0, &["--resume", SID]));
    wait("unter der Id", || b.runs().len() == 3);
    assert_eq!(b.runs()[2][..2], ["konto=drei", "wer=drei"]);
}

#[test]
fn a_switch_in_the_middle_of_work_goes_on_with_the_same_talk_under_the_other_account() {
    let b = signed_in();
    let mut win = b.attach(&as_account(&b, account("main", "eins"), 0, &["--model", "opus", "Erste Frage"]));
    wait("läuft", || b.runs().len() == 1 && reported(&b, SID));
    assert_eq!(b.runs()[0][..2], ["konto=main", "wer=eins"]);
    gone(&mut win);

    let switch = as_account(&b, account("zwei", "zwei"), 5, &["--resume", SID, "--model", "opus", "Mach weiter"]);
    let mut win = b.attach(&switch);
    wait("unter dem anderen Konto", || b.runs().len() == 2);
    let runs = b.runs();
    assert_eq!(runs[1][..2], ["konto=zwei", "wer=zwei"]);
    assert!(!alive(&runs[0]), "das alte claude ist zu Ende, bevor das neue beginnt");
    let at = runs[1].iter().position(|a| a == "--resume").unwrap();
    let new = runs[1][at + 1].clone();
    assert_ne!(new, SID, "eine Session eines anderen Kontos geht als Kopie weiter");
    assert_eq!(runs[1][at + 2..], ["--model", "opus", "Mach weiter"]);
    let log = std::fs::read_to_string(b.home().join(".claude/projects/p").join(format!("{new}.jsonl"))).unwrap();
    assert!(log.contains("\"accountUuid\":\"zwei\""));
    wait("gemeldet", || reported(&b, &new));

    // Netz weg: derselbe Auftrag kommt noch einmal und findet alles erledigt.
    gone(&mut win);
    let mut win = b.attach(&switch);
    wait("wieder angehängt", || b.tmux(&["list-clients"]).lines().count() == 1);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(b.runs().len(), 2, "kein zweites claude");

    // Server neu gestartet: gleiches Konto, gleiches Gespräch, der Auftrag nicht noch einmal.
    b.tmux(&["kill-server"]);
    assert_eq!(exit_code(&mut win), 75);
    let _win = b.attach(&switch);
    wait("nach dem Neustart", || b.runs().len() == 3);
    let last = b.runs().pop().unwrap();
    assert_eq!(last[..2], ["konto=zwei", "wer=zwei"]);
    assert!(last.contains(&new) && !last.contains(&"Mach weiter".to_string()), "{last:?}");
}

#[test]
fn whoever_was_cut_off_while_working_waits_for_input_afterwards() {
    let b = signed_in();
    let mut win = b.attach(&as_account(&b, account("main", "eins"), 0, &["Erste Frage"]));
    wait("läuft", || b.runs().len() == 1 && reported(&b, SID));
    gone(&mut win);
    // Das fortgesetzte claude steht still an der Eingabezeile.
    std::fs::write(b.home().join("still"), "").unwrap();
    let mut win = b.attach(&as_account(&b, account("zwei", "zwei"), 5, &["--resume", SID]));
    wait("gewechselt", || b.runs().len() == 2);
    let at = b.runs()[1].iter().position(|a| a == "--resume").unwrap();
    let copy = b.runs()[1][at + 1].clone();
    let st: serde_json::Value = serde_json::from_str(&state(&b)).unwrap();
    assert_eq!((st["status"].as_str(), st["session_id"].as_str()), (Some("idle"), Some(copy.as_str())));
    assert!(st["transcript"].as_str().unwrap().ends_with(&format!("/{copy}.jsonl")), "{st}");

    // Ebenso nach einem Neustart des Servers mitten in der Antwort.
    let file = b.home().join(".local/share/agent-deck/sessions/d1-A1-1/state/A1.json");
    std::fs::write(&file, state(&b).replace("\"idle\"", "\"thinking\"")).unwrap();
    b.tmux(&["kill-server"]);
    exit_code(&mut win);
    assert!(b.server(&["boot"]).status().unwrap().success());
    wait("wieder da", || b.runs().len() == 3);
    assert!(state(&b).contains("\"status\":\"idle\""), "{}", state(&b));
}

#[test]
fn a_window_that_still_names_the_old_talk_never_leads_away_from_the_copy() {
    let b = signed_in();
    let projects = b.home().join(".claude/projects/p");
    std::fs::create_dir_all(&projects).unwrap();
    let owner = format!("{{\"type\":\"session-owner\",\"sessionId\":\"{SID}\",\"accountUuid\":\"eins\",\"organizationUuid\":\"org\"}}\n");
    std::fs::write(projects.join(format!("{SID}.jsonl")), owner).unwrap();
    let window = as_account(&b, account("zwei", "zwei"), 0, &["--resume", SID]);
    let talk = |n: usize| {
        let run = b.runs()[n].clone();
        run[run.iter().position(|a| a == "--resume").unwrap() + 1].clone()
    };
    let mut win = b.attach(&window);
    wait("läuft", || b.runs().len() == 1);
    let copy = talk(0);
    assert_ne!(copy, SID);
    wait("gemeldet", || reported(&b, &copy));
    // Danach fragt niemand mehr etwas, und der Server startet zweimal neu.
    std::fs::write(b.home().join("still"), "").unwrap();
    for n in 1..3 {
        std::thread::sleep(Duration::from_millis(50));
        b.tmux(&["kill-server"]);
        exit_code(&mut win);
        win = b.attach(&window);
        wait("wieder da", || b.runs().len() == n + 1);
        assert_eq!(talk(n), copy, "Neustart {n}");
    }
}

#[test]
fn an_agent_nobody_has_asked_anything_starts_afresh_under_the_other_account() {
    let b = signed_in();
    std::fs::write(b.home().join("ungefragt"), "").unwrap();
    let mut win = b.attach(&as_account(&b, account("main", "eins"), 0, &["--model", "opus"]));
    wait("läuft", || b.runs().len() == 1 && reported(&b, SID));
    gone(&mut win);
    let _win = b.attach(&as_account(&b, account("zwei", "zwei"), 5, &["--model", "opus"]));
    wait("unter dem anderen Konto", || b.runs().len() == 2);
    let last = b.runs().pop().unwrap();
    assert_eq!(last[..2], ["konto=zwei", "wer=zwei"]);
    assert!(!last.contains(&"--resume".to_string()), "{last:?}");
}

#[test]
fn after_a_switch_a_deck_started_anew_goes_on_with_the_talk_as_it_stands_there() {
    let b = signed_in();
    let mut win = b.attach(&as_account(&b, account("main", "eins"), 5, &["Erste Frage"]));
    wait("läuft", || b.runs().len() == 1 && reported(&b, SID));
    std::thread::sleep(Duration::from_millis(50));
    b.tmux(&["kill-server"]);
    exit_code(&mut win);
    // Das neue Deck weiß nichts mehr von dem Neustart und kennt nur ein älteres Gespräch.
    let old = "00000000-0000-4000-8000-0000000000aa";
    let _win = b.attach(&as_account(&b, account("main", "eins"), 0, &["--resume", old]));
    wait("wieder da", || b.runs().len() == 2);
    let last = b.runs().pop().unwrap();
    assert!(last.contains(&SID.to_string()) && !last.contains(&old.to_string()), "{last:?}");
}

#[test]
fn two_windows_asking_for_the_same_switch_start_one_claude() {
    let b = signed_in();
    let mut win = b.attach(&as_account(&b, account("main", "eins"), 0, &[]));
    wait("läuft", || b.runs().len() == 1 && reported(&b, SID));
    gone(&mut win);
    std::fs::write(b.home().join("stur"), "").unwrap();
    let switch = as_account(&b, account("drei", "drei"), 7, &["--resume", SID]);
    let _both = [b.attach(&switch), b.attach(&switch)];
    wait("gewechselt", || b.runs().len() == 2);
    std::thread::sleep(Duration::from_millis(500));
    let runs = b.runs();
    assert_eq!(runs.len(), 2);
    assert_eq!(runs.iter().filter(|r| alive(r)).count(), 1);
}

#[test]
fn an_agent_of_an_older_version_keeps_running_and_counts_for_the_account_it_uses() {
    let b = signed_in();
    let _win = b.attach(&b.spec("d1-A1-1", &[]));
    wait("läuft", || b.runs().len() == 1 && reported(&b, SID));
    let live = b.home().join(".local/share/agent-deck/sessions/d1-A1-1/state/usage-live");
    std::fs::create_dir_all(&live).unwrap();
    std::fs::write(live.join("main.json"), "{\"ts\":1}").unwrap();

    // Auf diesem Laptop heißt das Konto von `~/.claude` anders.
    let list = vec![account("main", "zwei"), account("arbeit", "eins")];
    let mut f = Feed::open(&b, start(&b));
    f.send(ToServer::Accounts { accounts: list });
    f.until("Konto", |m| matches!(m, ToDeck::Live { sessions } if sessions.iter().any(|s| s.account.as_deref() == Some("arbeit"))));
    f.until("Verbrauch", |m| matches!(m, ToDeck::Usage { account, .. } if account == "arbeit"));
    assert_eq!(b.runs().len(), 1);
}

#[test]
fn the_transcript_of_every_account_is_reported_at_the_shared_place() {
    let b = signed_in();
    let _win = b.attach(&as_account(&b, account("zwei", "zwei"), 0, &[]));
    let mut f = Feed::open(&b, start(&b));
    f.send(ToServer::Accounts { accounts: three() });
    let ToDeck::Log { path, .. } = f.until("Transcript", |m| matches!(m, ToDeck::Log { .. })) else { unreachable!() };
    assert_eq!(PathBuf::from(path), b.home().join(".claude/projects/p").join(format!("{SID}.jsonl")));
    let ToDeck::File { text, .. } = f.until("Zustand", |m| matches!(m, ToDeck::File { file, .. } if file == "json")) else { unreachable!() };
    assert!(!text.contains("agent-deck/accounts"), "{text}");
}

#[test]
fn a_removed_account_leaves_the_server_but_never_takes_the_shared_folder_or_another_laptop_with_it() {
    let b = signed_in();
    let skill = b.home().join(".claude/skills/x");
    std::fs::write(&skill, "s").unwrap();
    let mut f = Feed::open(&b, start(&b));
    f.send(ToServer::Accounts { accounts: three() });
    f.until("Stand", |m| !states(m).is_empty());
    let mut other = start(&b);
    if let ToServer::Start { deck, .. } = &mut other {
        *deck = "d2".into();
    }
    let mut g = Feed::open(&b, other);
    g.send(ToServer::Accounts { accounts: vec![account("main", "drei")] });
    g.until("Stand", |m| states(m) == [("main", LoginState::SignedIn)]);

    f.send(ToServer::Accounts { accounts: three()[..1].to_vec() });
    wait("weggeräumt", || !folder(&b, "zwei").exists());
    assert!(folder(&b, "drei").join(".credentials.json").exists(), "der andere Laptop braucht es noch");
    assert!(skill.exists() && b.home().join(".claude/.credentials.json").exists());
}

#[test]
fn a_foreign_sign_in_in_the_home_folder_stays_and_the_main_account_gets_its_own_folder() {
    let b = server();
    browser(&b, &["chef"]);
    let list = vec![account("main", "chef")];
    assert_eq!(login(&b, &list, "").0, 0);
    assert!(folder(&b, "chef").join(".credentials.json").exists());
    let _win = b.attach(&as_account(&b, list[0].clone(), 0, &[]));
    wait("läuft", || b.runs().len() == 1);
    assert_eq!(b.runs()[0][..2], ["konto=main", "wer=chef"]);
    assert!(std::fs::read_to_string(b.home().join(".claude.json")).unwrap().contains("eins"));
}

#[test]
fn the_account_in_the_home_folder_asks_for_no_trust_another_account_already_gave() {
    let b = signed_in();
    let spec = as_account(&b, account("main", "eins"), 0, &[]);
    std::fs::write(folder(&b, "zwei").join(".claude.json"), serde_json::json!({"projects": {&spec.cwd: {"hasTrustDialogAccepted": true}}}).to_string()).unwrap();
    let mut win = b.attach(&spec);
    wait("läuft", || b.runs().len() == 1);
    let home: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(b.home().join(".claude.json")).unwrap()).unwrap();
    assert_eq!(home["projects"][&spec.cwd]["hasTrustDialogAccepted"], true);
    assert_eq!(home["oauthAccount"]["accountUuid"], "eins");
    gone(&mut win);
}
