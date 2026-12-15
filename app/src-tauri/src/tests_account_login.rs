//! Das Anmeldefenster eines Kontos kommt nach vorn, sobald es da ist: Windows Terminal
//! darf es kurz nach einem Klick im Deck nicht selbst aktivieren.

use deck_win::{Hwnd, Rect};

use crate::tests_accounts::three_accounts;

const T0: f64 = 5_000.0;

#[test]
fn the_login_window_is_brought_to_the_front_once_when_it_shows_up() {
    let mut r = three_accounts();
    r.deck.sign_in_account("a2").unwrap();
    r.deck.tick(T0);
    assert!(r.desk.focused().is_empty(), "noch kein Fenster da");

    r.desk.add_wt(Hwnd(77), "Claude a2", Rect { left: 0, top: 0, right: 800, bottom: 600 }, false);
    r.deck.tick(T0 + 1.0);
    assert_eq!(r.desk.focused(), vec![Hwnd(77)]);
    r.deck.tick(T0 + 2.0);
    assert_eq!(r.desk.focused(), vec![Hwnd(77)], "einmal, danach gehört das Fenster dem Nutzer");
}

#[test]
fn a_login_window_of_another_account_is_left_alone() {
    let mut r = three_accounts();
    r.desk.add_wt(Hwnd(78), "Claude a3", Rect { left: 0, top: 0, right: 800, bottom: 600 }, false);
    r.deck.sign_in_account("a2").unwrap();
    r.deck.tick(T0);
    assert!(r.desk.focused().is_empty());
}
