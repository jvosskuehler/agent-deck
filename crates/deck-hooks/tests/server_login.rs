//! Die Anmeldungen der Konten auf dem Server.
#![cfg(unix)]

mod server_support;

use std::process::Stdio;

use deck_core::remote::accounts::{LoginState, PAGE_MARK, ServerAccount};
use deck_core::remote::proto::ToServer;
use server_support::accounts::*;
use server_support::*;

#[test]
fn the_wrong_account_in_the_browser_is_signed_out_again_and_asked_once_more() {
    let b = server();
    let two = &three()[..2];
    browser(&b, &["fremd", "zwei"]);
    let (code, text) = login(&b, two, "\n");
    assert_eq!(code, 0, "{text}");
    assert!(text.contains("anderes Konto") && text.contains("ZWEI ist angemeldet"), "{text}");

    let b = server();
    browser(&b, &["fremd"]);
    let (code, text) = login(&b, two, "s\n");
    assert_eq!(code, 1);
    assert!(text.contains("Noch nicht angemeldet: ZWEI"), "{text}");
    assert!(!folder(&b, "zwei").join(".credentials.json").exists());
    assert!(b.home().join(".claude/.credentials.json").exists());
}

#[test]
fn an_expired_sign_in_is_reported_and_renewed() {
    let b = signed_in();
    std::fs::write(folder(&b, "zwei").join(".credentials.json"), "alt").unwrap();
    let mut f = Feed::open(&b, start(&b));
    f.send(ToServer::Accounts { accounts: three() });
    f.until("abgelaufen", |m| states(m).contains(&("zwei", LoginState::Expired)));
    browser(&b, &["zwei"]);
    assert_eq!(login(&b, &three(), "").0, 0);
    f.until("wieder gut", |m| states(m).contains(&("zwei", LoginState::SignedIn)));
}

#[test]
fn renewing_early_with_the_wrong_account_keeps_the_sign_in_that_still_works() {
    let b = signed_in();
    let own = folder(&b, "zwei");
    std::fs::write(own.join(".credentials.json"), "bald").unwrap();
    browser(&b, &["fremd"]);
    let (code, text) = login(&b, &three(), "s\n");
    assert_eq!(code, 0, "{text}");
    assert!(text.contains("anderes Konto"), "{text}");
    assert_eq!(std::fs::read_to_string(own.join(".credentials.json")).unwrap(), "bald");
    assert!(std::fs::read_to_string(own.join(".claude.json")).unwrap().contains("\"zwei\""));
    let left = std::fs::read_dir(&own).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with(".credentials")).count();
    assert_eq!(left, 1, "keine zweite Datei mit der Anmeldung");
}

#[test]
fn the_mail_for_the_sign_in_page_comes_from_the_list_and_not_from_the_command_line() {
    let b = server();
    let mut f = Feed::open(&b, start(&b));
    f.send(ToServer::Accounts { accounts: three() });
    f.until("Stand", |m| !states(m).is_empty());
    browser(&b, &["zwei", "drei"]);
    let bare: Vec<ServerAccount> = three().into_iter().map(|a| ServerAccount { mail: None, ..a }).collect();
    assert_eq!(login(&b, &bare, "").0, 0);
    let asked = std::fs::read_to_string(b.home().join("logins.txt")).unwrap();
    assert!(asked.contains("zwei@example.org") && asked.contains("drei@example.org"), "{asked}");
}

#[test]
fn the_laptop_gets_every_sign_in_page_of_its_own_run() {
    let b = server();
    let mut c = b.server(&["login-pages", "lauf1"]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let keep = c.stdin.take();
    browser(&b, &["zwei", "drei"]);
    assert_eq!(login(&b, &three(), "").0, 0);
    let mut code = None;
    wait("Ende mit dem Durchgang", || {
        code = c.try_wait().unwrap();
        code.is_some()
    });
    drop(keep);
    let text = String::from_utf8_lossy(&c.wait_with_output().unwrap().stdout).into_owned();
    // Der gespielte Browser ist sofort fertig: die letzte Seite darf mit dem Ordner gehen.
    assert!(text.starts_with(&format!("{PAGE_MARK}https://claude.com/")), "{text}");
}

#[test]
fn a_claude_only_another_shell_knows_is_found_and_the_existing_folder_stays_as_it_is() {
    let b = server();
    std::fs::create_dir_all(b.home().join(".local/bin")).unwrap();
    std::fs::rename(b.home().join("bin/claude"), b.home().join(".local/bin/claude")).unwrap();
    std::fs::write(b.home().join(".bash_profile"), "export PATH=/usr/bin:/bin\n").unwrap();
    let before = r#"{"model": "opus", "hooks": {"Stop": []}}"#;
    std::fs::write(b.home().join(".claude/settings.json"), before).unwrap();
    let signed = std::fs::read_to_string(b.home().join(".claude.json")).unwrap();

    browser(&b, &["zwei"]);
    let (code, text) = login(&b, &three()[..2], "");
    assert_eq!(code, 0, "{text}");
    let mut w = b.attach(&as_account(&b, account("zwei", "zwei"), 0, &["hallo"]));
    wait("Start", || reported(&b, SID));
    gone(&mut w);
    assert_eq!(std::fs::read_to_string(b.home().join(".claude/settings.json")).unwrap(), before);
    assert_eq!(std::fs::read_to_string(b.home().join(".claude/.credentials.json")).unwrap(), "da");
    assert_eq!(std::fs::read_to_string(b.home().join(".claude.json")).unwrap(), signed);
}

#[test]
fn without_claude_the_sign_in_says_so_instead_of_asking_in_vain() {
    let b = server();
    std::fs::remove_file(b.home().join("bin/claude")).unwrap();
    std::fs::write(b.home().join(".bash_profile"), "export PATH=/usr/bin:/bin\n").unwrap();
    let (code, text) = login(&b, &three(), "");
    assert_eq!(code, 1);
    assert!(text.contains("REMOTE_CLAUDE_MISSING") && !text.contains("Konto 1"), "{text}");
}
