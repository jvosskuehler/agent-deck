//! Die Start-Spec nennt den Hooks die Id des Kontos (`AGENT_DECK_ACCOUNT_ID`).

use deck_core::accounts::MAIN;
use deck_core::wt_spec::{LaunchAccount, decode_spec, launch_spec, launch_spec_for};

#[test]
fn the_launch_spec_names_the_account_id_for_the_hooks() {
    let argv: Vec<String> = Vec::new();
    let other = LaunchAccount { id: "a2".into(), config_dir: Some("C:\\a2".into()), label: None };
    assert_eq!(decode_spec(&launch_spec_for("A1", "C:\\state", &argv, Some(&other))).unwrap()["account_id"], "a2");
    let main = LaunchAccount { id: MAIN.into(), config_dir: None, label: None };
    assert_eq!(decode_spec(&launch_spec_for("A1", "C:\\state", &argv, Some(&main))).unwrap()["account_id"], MAIN);
    assert!(decode_spec(&launch_spec("A1", "C:\\state", &argv)).unwrap().get("account_id").is_none(), "ohne Konto gilt main");
}
