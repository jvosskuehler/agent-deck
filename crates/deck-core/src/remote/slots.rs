//! Welche `tmux`-Sitzung auf dem Server zu welchem Slot gehört (`remote_slots.json`).
//!
//! Der Name einer Sitzung ist je Agent eindeutig, nicht je Slot: Slot-Namen werden
//! wiederverwendet, und ein neuer Agent darf nie in der Sitzung des vorigen landen, auch
//! wenn dessen Ende den Server noch nicht erreicht hat.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

pub const FILE: &str = "remote_slots.json";

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Entry {
    /// Slot im Deck; `None` = läuft auf dem Server ohne Fenster.
    pub slot: Option<String>,
    /// Zuletzt gemeldete Session.
    pub session_id: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RemoteSlots {
    pub sessions: BTreeMap<String, Entry>,
    /// Auf dem Server noch zu beenden; bleibt stehen, bis er es bestätigt.
    pub kills: BTreeSet<String>,
}

/// Kennung für einen Namen auf dem Server: nur Kleinbuchstaben und Ziffern.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 64 && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// Ein neuer Name: `<deck>-<slot>-<Zeit>`.
pub fn fresh_name(deck_id: &str, slot: &str, now_ms: u64) -> String {
    format!("{deck_id}-{slot}-{now_ms:x}")
}

/// Der Slot, unter dem die Hooks auf dem Server melden: der aus dem Namen, auch wenn der
/// Agent im Deck inzwischen anders heißt. So passen die Dateien dort über jeden Neustart.
pub fn server_slot(name: &str) -> &str {
    name.split('-').nth(1).unwrap_or(name)
}

impl RemoteSlots {
    /// Die Sitzung für ein Fenster im Slot `slot`: dieselbe, wenn Session `sid` dort schon
    /// läuft; sonst die von `reattach` (Slot vor dem Neustart, noch ohne Gespräch), sonst
    /// eine neue. Trägt den Slot ein und nimmt ein vorgemerktes Ende zurück.
    pub fn open(&mut self, slot: &str, sid: Option<&str>, reattach: Option<&str>, fresh: String) -> String {
        let by_sid = sid.and_then(|s| self.sessions.iter().find(|(_, e)| e.session_id == s)).map(|(n, _)| n.clone());
        let by_slot = || {
            let old = reattach.filter(|_| sid.is_none())?;
            self.sessions.iter().find(|(_, e)| e.slot.as_deref() == Some(old) && e.session_id.is_empty()).map(|(n, _)| n.clone())
        };
        let name = by_sid.or_else(by_slot).filter(|n| !self.kills.contains(n)).unwrap_or(fresh);
        self.free(slot);
        let e = self.sessions.entry(name.clone()).or_default();
        e.slot = Some(slot.to_string());
        if let Some(s) = sid {
            e.session_id = s.to_string();
        }
        name
    }

    /// Ein neues Fenster für dieselbe Sitzung im selben Slot.
    pub fn reopen(&mut self, name: &str, sid: Option<&str>) {
        if let Some((e, s)) = self.sessions.get_mut(name).zip(sid) {
            e.session_id = s.to_string();
        }
    }

    /// Kein Fenster mehr im Slot; die Sitzung läuft auf dem Server weiter.
    pub fn free(&mut self, slot: &str) {
        for e in self.sessions.values_mut().filter(|e| e.slot.as_deref() == Some(slot)) {
            e.slot = None;
        }
    }

    /// Der Agent im Slot ist zu: seine Sitzung auf dem Server soll enden.
    pub fn close(&mut self, slot: &str) -> Option<String> {
        let name = self.name_of(slot)?.to_string();
        self.free(slot);
        self.kills.insert(name.clone());
        Some(name)
    }

    /// Eine Sitzung ohne Fenster beenden; `false`, wenn sie wieder eins hat.
    pub fn end(&mut self, name: &str) -> bool {
        let lone = self.sessions.get(name).is_some_and(|e| e.slot.is_none());
        lone && self.kills.insert(name.to_string())
    }

    pub fn killed(&mut self, name: &str) {
        self.kills.remove(name);
        self.sessions.remove(name);
    }

    pub fn name_of(&self, slot: &str) -> Option<&str> {
        self.sessions.iter().find(|(_, e)| e.slot.as_deref() == Some(slot)).map(|(n, _)| n.as_str())
    }

    pub fn slot_of(&self, name: &str) -> Option<&str> {
        self.sessions.get(name)?.slot.as_deref()
    }

    /// Der Server nennt seine Sitzungen (Name, Session). Unbekannte kommen ohne Slot dazu
    /// (dieses Deck hat seine Datei verloren), beendete ohne Fenster fallen heraus.
    /// `true` = etwas hat sich geändert.
    pub fn sync(&mut self, live: &[(String, String)]) -> bool {
        let before = self.clone();
        for (name, sid) in live.iter().filter(|(n, _)| valid_name(n)) {
            let e = self.sessions.entry(name.clone()).or_default();
            if !sid.is_empty() {
                e.session_id = sid.clone();
            }
        }
        self.sessions.retain(|n, e| e.slot.is_some() || live.iter().any(|(l, _)| l == n));
        *self != before
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn live(v: &[(&str, &str)]) -> Vec<(String, String)> {
        v.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
    }

    #[test]
    fn a_new_agent_in_a_reused_slot_never_gets_the_old_session() {
        let mut s = RemoteSlots::default();
        assert_eq!(s.open("A1", None, None, "d-A1-1".into()), "d-A1-1");
        assert_eq!(s.close("A1").as_deref(), Some("d-A1-1"));
        assert_eq!(s.open("A1", None, None, "d-A1-2".into()), "d-A1-2");
        assert_eq!(s.name_of("A1"), Some("d-A1-2"));
        assert!(s.kills.contains("d-A1-1"), "das Ende wartet, bis der Server es bestätigt");
        s.killed("d-A1-1");
        assert!(s.kills.is_empty() && !s.sessions.contains_key("d-A1-1"));
    }

    #[test]
    fn a_running_session_is_found_again_by_its_id_even_under_another_slot() {
        let mut s = RemoteSlots::default();
        s.open("A1", None, None, "n1".into());
        s.sync(&live(&[("n1", "sid-1")]));
        assert_eq!(s.open("A3", Some("sid-1"), Some("A1"), "n2".into()), "n1");
        assert_eq!((s.slot_of("n1"), s.name_of("A1")), (Some("A3"), None));
        assert_eq!(s.open("B1", Some("sid-9"), None, "n3".into()), "n3", "unbekannt: neu mit --resume");
    }

    #[test]
    fn an_agent_without_a_conversation_comes_back_by_its_slot() {
        let mut s = RemoteSlots::default();
        s.open("A1", None, None, "n1".into());
        assert_eq!(s.open("A1", None, Some("A1"), "n2".into()), "n1");
        assert_eq!(s.open("A1", None, None, "n3".into()), "n3", "ein neuer Agent fragt nicht danach");
    }

    #[test]
    fn a_closed_session_is_not_revived_but_resumed_in_a_new_one() {
        let mut s = RemoteSlots::default();
        s.open("A1", Some("sid"), None, "n1".into());
        s.close("A1");
        assert_eq!(s.open("A1", Some("sid"), None, "n2".into()), "n2");
        assert!(s.kills.contains("n1"));
    }

    #[test]
    fn the_servers_list_adds_strangers_and_drops_what_ended_without_a_window() {
        let mut s = RemoteSlots::default();
        s.open("A1", None, None, "n1".into());
        s.open("A2", None, None, "n2".into());
        s.free("A2");
        assert!(s.sync(&live(&[("n9", "sid-9"), ("böse name", "x")])));
        assert_eq!(s.sessions.keys().collect::<Vec<_>>(), ["n1", "n9"], "A1 kann gerade erst starten");
        assert!(!s.sync(&live(&[("n9", "sid-9")])));
    }
}
