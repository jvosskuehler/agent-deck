use super::*;
use serde_json::json;

const OLD: &str = "11111111-1111-1111-1111-111111111111";
const NEW: &str = "22222222-2222-2222-2222-222222222222";

fn owner(account: &str, org: &str) -> Owner {
    Owner { account: account.into(), org: org.into() }
}

fn owner_line(account: &str) -> String {
    format!(r#"{{"type":"session-owner","accountUuid":"{account}","organizationUuid":"org","via":"login","sessionId":"{OLD}"}}"#)
}

#[test]
fn the_last_owner_entry_counts() {
    let t = format!("{}\n{{\"type\":\"user\"}}\n{}\n", owner_line("a"), owner_line("b"));
    assert_eq!(last_owner(t.as_bytes()), Some(owner("b", "org")));
    assert_eq!(last_owner(b"{\"type\":\"user\"}\n"), None);
}

#[test]
fn the_signed_in_account_comes_from_oauth_account() {
    let cfg = json!({"oauthAccount": {"accountUuid": "a", "organizationUuid": "org", "emailAddress": "x@y"}});
    assert_eq!(owner_of_config(&cfg), Some(owner("a", "org")));
    assert_eq!(owner_of_config(&json!({"oauthAccount": {"accountUuid": "a"}})), None);
}

#[test]
fn the_deck_copies_only_between_accounts_of_one_organization() {
    let target = owner("b", "org");
    assert!(needs_copy(Some(&owner("a", "org")), &target));
    assert!(!needs_copy(Some(&owner("b", "org")), &target), "schon im Besitz des Zielkontos");
    assert!(!needs_copy(Some(&owner("a", "fremd")), &target), "andere Organisation: claude fragt");
    assert!(!needs_copy(None, &target));
}

#[test]
fn the_copy_belongs_to_the_target_under_the_new_session_id() {
    let t = format!(
        "{}\n{{\"type\":\"user\",\"message\":{{\"content\":\"{OLD}\"}},\"sessionId\":\"{OLD}\"}}\n",
        owner_line("a")
    );
    let out = String::from_utf8(copied(t.as_bytes(), OLD, NEW, &owner("b", "org"))).unwrap();
    assert_eq!(last_owner(out.as_bytes()), Some(owner("b", "org")));
    assert!(!out.contains(&format!("\"sessionId\":\"{OLD}\"")));
    assert!(out.contains(&format!("\"content\":\"{OLD}\"")), "Text im Gespräch bleibt, wie er ist");
    assert!(out.ends_with('\n'));
    assert_eq!(out.lines().count(), 2);
}

#[test]
fn branch_titles_from_claude_code_are_dropped_but_a_rename_stays() {
    let lines = [
        format!(r#"{{"type":"custom-title","customTitle":"Mein Name","sessionId":"{OLD}"}}"#),
        format!(r#"{{"type":"custom-title","customTitle":"Mein Name (Branch)","sessionId":"{OLD}"}}"#),
        format!(r#"{{"type":"agent-name","agentName":"Server ist zurück (Branch 2)","sessionId":"{OLD}"}}"#),
        format!(r#"{{"type":"custom-title","customTitle":"Plan (Branch Office)","sessionId":"{OLD}"}}"#),
    ];
    let out = String::from_utf8(copied(lines.join("\n").as_bytes(), OLD, NEW, &owner("b", "org"))).unwrap();
    assert!(out.contains("\"Mein Name\""));
    assert!(!out.contains("(Branch)"));
    assert!(!out.contains("(Branch 2)"));
    assert!(out.contains("(Branch Office)"));
}

#[test]
fn the_companion_folder_is_copied_with_all_subfolders_unchanged() {
    let d = tempfile::tempdir().unwrap();
    let from = d.path().join("old");
    fs::create_dir_all(from.join("subagents")).unwrap();
    fs::create_dir_all(from.join("tool-results")).unwrap();
    fs::write(from.join("subagents").join("agent-a1.jsonl"), b"{\"sessionId\":\"old\"}\n").unwrap();
    fs::write(from.join("subagents").join("agent-a1.meta.json"), b"{}").unwrap();
    fs::write(from.join("tool-results").join("r.txt"), b"x").unwrap();
    let to = d.path().join("new");
    assert_eq!(copy_tree(&from, &to), TreeCopy { files: 3, failed: 0 });
    assert_eq!(fs::read(to.join("subagents").join("agent-a1.jsonl")).unwrap(), b"{\"sessionId\":\"old\"}\n");
    assert!(to.join("tool-results").join("r.txt").is_file());
    assert!(from.join("subagents").join("agent-a1.jsonl").is_file(), "das Original bleibt");
}

#[test]
fn a_session_without_companion_folder_has_nothing_to_copy() {
    let d = tempfile::tempdir().unwrap();
    let to = d.path().join("new");
    assert_eq!(copy_tree(&d.path().join("fehlt"), &to), TreeCopy::default());
    assert!(!to.exists());
}

#[test]
fn a_folder_link_inside_is_skipped_not_followed() {
    let d = tempfile::tempdir().unwrap();
    let outside = d.path().join("outside");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("secret.txt"), b"x").unwrap();
    let from = d.path().join("old");
    fs::create_dir_all(&from).unwrap();
    fs::write(from.join("a.txt"), b"a").unwrap();
    #[cfg(windows)]
    let linked = std::os::windows::fs::symlink_dir(&outside, from.join("link")).is_ok();
    #[cfg(not(windows))]
    let linked = std::os::unix::fs::symlink(&outside, from.join("link")).is_ok();
    let to = d.path().join("new");
    assert_eq!(copy_tree(&from, &to).files, 1);
    if linked {
        assert!(!to.join("link").exists(), "die Verknüpfung wird weder kopiert noch verfolgt");
    }
}

#[test]
fn the_copy_lies_beside_the_original_and_only_for_another_account_of_the_same_organisation() {
    let d = tempfile::tempdir().unwrap();
    let owner = |acc: &str, org: &str| format!("{{\"type\":\"session-owner\",\"sessionId\":\"old\",\"accountUuid\":\"{acc}\",\"organizationUuid\":\"{org}\"}}\n");
    let log = d.path().join("old.jsonl");
    fs::write(&log, owner("a", "o")).unwrap();
    let config = d.path().join(".claude.json");
    let sign_in = |acc: &str, org: &str| fs::write(&config, format!("{{\"oauthAccount\":{{\"accountUuid\":\"{acc}\",\"organizationUuid\":\"{org}\"}}}}")).unwrap();
    sign_in("a", "o");
    assert_eq!(copy_beside(&log, "old", &config, "new".into()).unwrap(), None);
    sign_in("b", "other");
    assert_eq!(copy_beside(&log, "old", &config, "new".into()).unwrap(), None);
    sign_in("b", "o");
    assert_eq!(copy_beside(&log, "old", &config, "new".into()).unwrap().unwrap().session_id, "new");
    assert_eq!(last_owner(&fs::read(d.path().join("new.jsonl")).unwrap()).unwrap().account, "b");
    assert_eq!(last_owner(&fs::read(&log).unwrap()).unwrap().account, "a");
}
