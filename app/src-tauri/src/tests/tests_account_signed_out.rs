//! Das Standardkonto verliert seine Anmeldung: neue Agenten starten unter dem Hauptkonto,
//! das Panel sagt es, und nach der neuen Anmeldung ziehen sie zum Standard.

use deck_core::account_settle::SETTLE_S;
use deck_core::accounts::MAIN;

use crate::tests_accounts::{dir_of, three_accounts};

const T0: f64 = 5_000.0;

#[test]
fn a_new_agent_under_a_signed_out_default_starts_under_the_main_account_and_moves_after_the_sign_in() {
    let mut r = three_accounts();
    r.deck.set_default_account("a2").unwrap();
    r.accounts.sign_out_dir(&dir_of(&r, "a2"));
    let v = r.deck.tick(T0);
    let n = v.account_notice.expect("das Panel sagt es");
    assert_eq!(n.text, "Privat ist nicht angemeldet.");
    assert_eq!(n.target_id.as_deref(), Some(MAIN), "Ausweg: ein angemeldetes Konto");

    r.deck.create_agent("B", T0);
    let spec = r.last_spec();
    assert!(spec.get("config_dir").is_none(), "nicht in die Anmeldung von Privat: {spec}");
    assert_eq!(spec["account"], "Konto 1");
    assert!(!r.deck.store.slot_accounts.contains_key("B1"), "läuft unter dem Hauptkonto, folgt dem Standard");

    r.wt_agent("B1", 40);
    r.state("B1", serde_json::json!({"slot": "B1", "status": "idle", "ts": T0}));
    r.deck.tick(T0 + 3.0);
    r.deck.tick(T0 + 3.0 + SETTLE_S);
    assert!(r.procs.killed.lock().unwrap().is_empty(), "wartet auf die Anmeldung");

    r.accounts.sign_in_dir(&dir_of(&r, "a2"), "b@example.org");
    r.deck.tick(T0 + 6.0);
    r.deck.tick(T0 + 6.0 + SETTLE_S);
    assert_eq!(*r.procs.killed.lock().unwrap(), vec![40], "zieht zum Standard");
    assert_eq!(r.last_spec()["account"], "Privat");
    assert!(r.deck.tick(T0 + 9.0 + SETTLE_S).account_notice.is_none());
}
