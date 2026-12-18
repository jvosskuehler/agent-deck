//! Das Deck setzt den Standard von selbst um, kurz bevor das Standardkonto voll ist. Wann
//! und wohin rechnen `deck_core::account_choice` und `account_limit::AutoMemo`; die nicht
//! festgelegten Agenten ziehen danach mit (`account_moves.rs`).

use std::collections::HashMap;

use deck_core::accounts::{self, Account};
use deck_core::accounts_view::AccountsInput;

use crate::applog::note;
use crate::deck::Deck;

impl Deck {
    /// Ist das Standardkonto kurz vor voll und hat ein anderes Luft, den Standard dorthin
    /// setzen, einmal je fälligem Konto (`AutoMemo`).
    pub(crate) fn switch_when_due(&mut self, list: &[Account], now: f64) {
        let (default, info, in_flight) = (self.default_account(list), self.account_info(list, now), HashMap::new());
        let input = AccountsInput { accounts: list, default: &default, slots: &self.store.slot_accounts, info: &info, in_flight: &in_flight };
        let due = input.due_ids(now);
        let Some(to) = self.acc.auto.switch(&default, &due, input.target(now)).map(String::from) else { return };
        let label = |id: &str| accounts::resolve(list, id).label.clone();
        note(format!("Konto: {} ({default}) kurz vor dem Limit, Standard von selbst auf {} ({to}) gesetzt", label(&default), label(&to)));
        accounts::set_default(&mut self.store.settings, &to);
        self.store.save_settings();
    }
}
