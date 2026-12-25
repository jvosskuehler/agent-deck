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
        self.remember_model_hits(now);
        let (default, info, in_flight) = (self.default_account(list), self.account_info(list, now), HashMap::new());
        let input = AccountsInput { accounts: list, default: &default, slots: &self.store.slot_accounts, info: &info, in_flight: &in_flight, on_server: &self.acc.on_server };
        let alive: Vec<String> = self.wt.alive_slots().into_keys().collect();
        let models = self.following_models(list, &default, &alive);
        let plain = input.due_ids(now);
        let mut due = plain.clone();
        due.extend(input.model_due_ids(&models, now).into_iter().filter(|id| !plain.contains(id)));
        // Nur wegen eines Modells: das Ziel muss dafür Luft haben, sonst weicht der Chat aus.
        let target = input.target_for(&models, !plain.contains(&default.as_str()), now);
        let Some(to) = self.acc.auto.switch(&default, &due, target).map(String::from) else { return };
        let label = |id: &str| accounts::resolve(list, id).label.clone();
        let limits = input.model_limits(&default, now);
        let reason = match models.iter().find_map(|m| limits.due_for(m)) {
            Some(model) if !plain.contains(&default.as_str()) => format!("Modell-Limit von {model} kurz vor voll"),
            _ => "kurz vor dem Limit".to_string(),
        };
        note(format!("Konto: {} ({default}) {reason}, Standard von selbst auf {} ({to}) gesetzt", label(&default), label(&to)));
        accounts::set_default(&mut self.store.settings, &to);
        self.store.save_settings();
    }
}
