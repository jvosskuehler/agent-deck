//! Schnelles Hin und Her am Standard: nur der Stand, der eine Weile hält, zieht einen
//! Agenten um (`deck_core::account_settle`).

use deck_core::account_settle::{REPORT_GAP_S, SETTLE_S};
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

#[test]
fn a_working_agent_whose_state_file_is_missing_for_a_moment_is_not_restarted() {
    let mut r = three_accounts();
    agent(&r, "B4", 40, "running");
    let file = deck_core::paths::state_path(&r.deck.paths.state_dir, "B4");
    let saved = std::fs::read(&file).unwrap();
    r.deck.tick(T0);
    r.deck.set_default_account("a2").unwrap();
    r.deck.tick(T0 + 1.0);
    r.deck.tick(T0 + 1.0 + SETTLE_S);

    std::fs::remove_file(&file).unwrap();
    r.deck.tick(T0 + 10.0);
    std::fs::write(&file, "{halb").unwrap();
    r.deck.tick(T0 + 11.0);
    std::fs::write(&file, &saved).unwrap();
    r.deck.tick(T0 + 12.0);
    std::fs::remove_file(&file).unwrap();
    r.deck.tick(T0 + 13.5);
    assert!(killed(&r).is_empty() && launches(&r).is_empty(), "jede Lücke zählt für sich");

    // Bleibt die Datei weg, hält den Agenten nichts mehr.
    r.deck.tick(T0 + 13.5 + REPORT_GAP_S);
    assert_eq!(killed(&r), vec![40]);
}
