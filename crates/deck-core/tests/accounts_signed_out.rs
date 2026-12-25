//! Ein Standardkonto, das seine Anmeldung verloren hat: neue Agenten starten nicht darunter
//! (claude stünde nur vor der Anmeldung), und das Panel sagt es mit einem Ausweg.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use deck_core::accounts::{self, Account, MAIN};
use deck_core::accounts_view::{AccountInfo, AccountsInput};
use deck_core::claude::usage::{Limit, UsageSnapshot};
use deck_core::i18n::Lang;
use serde_json::json;

const NOW: f64 = 1_794_180_000.0;

fn list() -> Vec<Account> {
    let s = json!({"accounts": [
        {"id": "a2", "label": "Privat", "dir": "C:\\app\\accounts\\a2"},
        {"id": "a3", "label": "Arbeit", "dir": "C:\\app\\accounts\\a3"},
    ]});
    accounts::list(s.as_object().unwrap(), Path::new("C:\\home\\.claude"), Lang::German)
}

fn usage(session: i64) -> UsageSnapshot {
    let limit = Limit { kind: "session".into(), group: "session".into(), label: "Session".into(), percent: Some(session), ..Limit::default() };
    UsageSnapshot { state: "ok".into(), limits: vec![limit], ..UsageSnapshot::default() }
}

/// Hauptkonto angemeldet (40 %), Privat (a2) nicht mehr, Arbeit (a3) angemeldet (10 %).
fn info() -> HashMap<String, AccountInfo> {
    let signed_in = |session| AccountInfo { signed_in: true, mail: None, usage: Some(usage(session)), live: None, model_hits: Vec::new() };
    HashMap::from([(MAIN.to_string(), signed_in(40)), ("a2".to_string(), AccountInfo::default()), ("a3".to_string(), signed_in(10))])
}

fn with<T>(default: &str, info: &HashMap<String, AccountInfo>, f: impl FnOnce(AccountsInput) -> T) -> T {
    let (list, slots, in_flight) = (list(), BTreeMap::new(), HashMap::new());
    f(AccountsInput { accounts: &list, default, slots: &slots, info, in_flight: &in_flight, on_server: &BTreeMap::new() })
}

#[test]
fn a_new_agent_starts_under_the_default_only_while_it_is_signed_in() {
    let info = info();
    assert_eq!(with("a3", &info, |i| i.start_account().to_string()), "a3");
    assert_eq!(with("a2", &info, |i| i.start_account().to_string()), MAIN, "das Hauptkonto gilt immer als angemeldet");
    let without_file = HashMap::from([("a2".to_string(), AccountInfo::default())]);
    assert_eq!(with(MAIN, &without_file, |i| i.start_account().to_string()), MAIN, "auch ohne Anmeldedatei (API-Schlüssel)");
}

#[test]
fn a_signed_out_default_gives_a_notice_with_the_freest_signed_in_account() {
    let info = info();
    let n = with("a2", &info, |i| i.notice(NOW, Lang::German)).unwrap();
    assert_eq!(n.text, "Privat ist nicht angemeldet.");
    assert_eq!((n.target_id.as_deref(), n.target_label.as_deref()), (Some("a3"), Some("Arbeit")));
    let n = with("a2", &info, |i| i.notice(NOW, Lang::English)).unwrap();
    assert_eq!(n.text, "Privat is not signed in.");
    assert_eq!(with("a3", &info, |i| i.notice(NOW, Lang::German)), None);
}
