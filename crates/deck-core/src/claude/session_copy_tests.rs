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
