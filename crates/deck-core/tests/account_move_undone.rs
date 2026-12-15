//! Ein Umzug, der nie stattfand: das Deck endete, bevor die alte Shell beendet war. Der
//! Eintrag nannte schon das Ziel und muss wieder sagen, unter welchem Konto er läuft.

use deck_core::account_rules::{after_move, agent_account, move_undone};
use deck_core::accounts::{self, MAIN, SlotAccount};
use deck_core::i18n::Lang;
use serde_json::json;

fn entry(account: &str, pinned: bool, pin_to: Option<&str>) -> SlotAccount {
    SlotAccount { account: account.into(), pinned, pin_to: pin_to.map(String::from) }
}

#[test]
fn a_pinned_agent_runs_under_its_old_account_again_and_still_wants_its_pin() {
    let before = entry("a3", true, Some("a2"));
    let after = after_move(Some(&before), "a2");
    assert_eq!(move_undone(after.as_ref(), "a3"), Some(before));
}

#[test]
fn an_agent_that_follows_the_default_runs_under_its_old_account_and_keeps_following() {
    let after = after_move(Some(&entry("a3", false, None)), "a2");
    assert_eq!(move_undone(after.as_ref(), "a3"), Some(entry("a3", false, None)));
    assert_eq!(move_undone(after.as_ref(), MAIN), None, "Hauptkonto ohne Festlegung braucht keinen Eintrag");
    let list = accounts::list(json!({"accounts": [{"id": "a2", "label": "Privat", "dir": "C:\\a2"}]}).as_object().unwrap(), std::path::Path::new("C:\\h"), Lang::German);
    let a = agent_account(move_undone(after.as_ref(), MAIN).as_ref(), "a2", &list);
    assert!(a.moving(), "er zieht danach wieder um");
}
