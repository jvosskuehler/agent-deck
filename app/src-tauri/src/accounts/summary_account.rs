//! Unter welchem Konto das Deck selbst `claude` aufruft (Lagebild) und neue Agenten
//! startet. Steht das Standardkonto am Limit, scheiterte sonst jeder Aufruf des Lagebilds,
//! obwohl ein anderes frei ist; ist es abgemeldet, stünde ein neuer Agent nur vor der
//! Anmeldung. Die Regeln stehen in `AccountsInput::service_account` und `start_account`.

use std::collections::HashMap;
use std::path::PathBuf;

use deck_core::accounts::{Account, MAIN};
use deck_core::accounts_view::AccountsInput;

use crate::deck::Deck;

impl Deck {
    /// Konfigurationsordner dieses Kontos; `None` = Hauptkonto.
    pub(crate) fn summary_account_dir(&self, now: f64) -> Option<PathBuf> {
        if !self.accounts_enabled() {
            return None;
        }
        let list = self.account_list();
        let (default, info, in_flight) = (self.default_account(&list), self.account_info(&list, now), HashMap::new());
        let input = AccountsInput { accounts: &list, default: &default, slots: &self.store.slot_accounts, info: &info, in_flight: &in_flight, on_server: &self.acc.on_server };
        let id = input.service_account(now);
        list.iter().find(|a| a.id == id && a.id != MAIN).map(|a| a.dir.clone())
    }

    /// Das Konto, unter dem ein neuer Agent startet.
    pub(crate) fn start_account(&self, list: &[Account]) -> String {
        let (default, info, in_flight) = (self.default_account(list), self.account_info(list, crate::now()), HashMap::new());
        let input = AccountsInput { accounts: list, default: &default, slots: &self.store.slot_accounts, info: &info, in_flight: &in_flight, on_server: &self.acc.on_server };
        input.start_account().to_string()
    }
}
