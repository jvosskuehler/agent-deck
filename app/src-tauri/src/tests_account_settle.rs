//! Schnelles Hin und Her am Standard: nur der Stand, der eine Weile hält, zieht einen
//! Agenten um (`deck_core::account_settle`).

use deck_core::account_settle::SETTLE_S;
use deck_core::accounts::MAIN;

use crate::tests_accounts::{agent, killed, launches, three_accounts};

const T0: f64 = 5_000.0;

#[test]
fn switching_the_default_back_and_forth_quickly_restarts_an_idle_agent_once_for_the_last_choice() {
    let mut r = three_accounts();
    agent(&r, "B4", 40, "idle");
    r.deck.tick(T0);
    for (i, id) in ["a2", "a3", "a2", MAIN, "a3"].into_iter().enumerate() {
        r.deck.set_default_account(id).unwrap();
        r.deck.tick(T0 + 0.4 * (i + 1) as f64);
    }
    assert!(launches(&r).is_empty(), "keiner der Zwischenstände");
    r.deck.tick(T0 + 2.0 + SETTLE_S);
    assert_eq!(killed(&r), vec![40]);
    assert_eq!(launches(&r).len(), 1);
    assert_eq!(r.last_spec()["account"], "Arbeit");
}

#[test]
fn a_default_that_comes_back_within_the_settle_time_restarts_nothing() {
    let mut r = three_accounts();
    agent(&r, "B4", 40, "idle");
    r.deck.tick(T0);
    r.deck.set_default_account("a2").unwrap();
    r.deck.tick(T0 + 0.4);
    r.deck.set_default_account(MAIN).unwrap();
    r.deck.tick(T0 + 0.8);
    r.deck.tick(T0 + 10.0);
    assert!(killed(&r).is_empty() && launches(&r).is_empty());
}
