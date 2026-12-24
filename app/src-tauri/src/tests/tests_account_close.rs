//! Schließen und Konten: beim Schließen vergisst das Deck den Konto-Eintrag des Slots
//! sofort, die Shell lebt aber noch einen Moment. In der Zeit darf kein Umzug beginnen.

use crate::tests_accounts::{agent, entry, killed, launches, three_accounts};

const T0: f64 = 5_000.0;

#[test]
fn an_agent_being_closed_is_not_moved_back_to_life_under_the_default_account() {
    let mut r = three_accounts();
    agent(&r, "B4", 40, "idle");
    r.deck.set_default_account("a2").unwrap();
    r.deck.store.set_slot_account("B4", Some(entry("a2", false, None)));
    r.deck.tick(T0);
    assert!(launches(&r).is_empty(), "läuft schon unter dem Standard: kein Umzug");

    r.deck.close_agent("B4");
    // Die Shell ist noch nicht tot, ihre PID-Datei steht noch (im Betrieb beendet sie der
    // Arbeiter erst unter dem Vorhang).
    r.wt_agent("B4", 40);
    r.deck.tick(T0 + 0.5);
    assert_eq!(killed(&r), vec![40], "nur das Schließen beendet die Shell");
    assert!(launches(&r).is_empty(), "kein neues Fenster für einen geschlossenen Agenten");
    assert!(r.deck.acc.moves.is_empty() && !r.deck.store.slot_accounts.contains_key("B4"));
}

#[test]
fn a_restart_is_refused_for_an_agent_the_deck_is_closing() {
    let mut r = three_accounts();
    agent(&r, "B4", 40, "idle");
    r.deck.tick(T0);
    r.deck.close_agent("B4");
    r.wt_agent("B4", 40);
    assert!(!r.deck.wt.restart_agent("B4", None, "", None, None, "main"));
    assert!(launches(&r).is_empty());
}
