//! Welche Sitzung zu welchem Slot gehört und wann sie auf dem Server endet oder neu startet.

use super::*;

impl Hub {
    /// Name der Sitzung für ein Fenster im Slot (`RemoteSlots::open`). Ihr Zustand kommt
    /// danach noch einmal vollständig: der Slot kann ein anderer sein als vorher.
    pub fn open(&self, slot: &str, sid: Option<&str>, reattach: Option<&str>) -> String {
        let mut i = self.lock();
        let fresh = fresh_name(&i.deck_id, slot, (unix_now() * 1000.0) as u64);
        // Ein verlangter Neustart gilt genau dieser Sitzung, auch wenn das Deck ihr Gespräch
        // noch nicht kennt: unter neuem Namen liefe die alte ohne Fenster weiter.
        let renewed = i.slots.name_of(slot).filter(|n| i.renews.contains_key(*n)).map(String::from);
        let name = match renewed {
            Some(n) => {
                i.slots.reopen(&n, sid);
                n
            }
            None => i.slots.open(slot, sid, reattach, fresh),
        };
        self.shared.save(&i);
        if let Some(m) = &mut i.mirror {
            m.forget(&name);
        }
        i.send(ToServer::Resend { name: name.clone() });
        self.shared.wake.notify_all();
        name
    }

    /// Der Agent im Slot ist zu, seine Sitzung auf dem Server soll enden. Ohne Verbindung
    /// geschieht das, sobald sie wieder steht.
    pub fn close(&self, slot: &str) -> bool {
        let mut i = self.lock();
        let Some(name) = i.slots.close(slot) else { return false };
        self.shared.save(&i);
        i.send(ToServer::Kill { name });
        self.shared.wake.notify_all();
        true
    }

    /// Das Fenster im Slot ist weg, die Sitzung läuft vorerst weiter. Liefert ihren Namen
    /// für ein späteres [`Hub::end`].
    pub fn detach(&self, slot: &str) -> Option<String> {
        let mut i = self.lock();
        let name = i.slots.name_of(slot)?.to_string();
        i.slots.free(slot);
        self.shared.save(&i);
        Some(name)
    }

    /// Die Sitzung beenden, wenn sie bis jetzt kein neues Fenster bekam.
    pub fn end(&self, name: &str) {
        let mut i = self.lock();
        if i.slots.end(name) {
            self.shared.save(&i);
            i.send(ToServer::Kill { name: name.to_string() });
            self.shared.wake.notify_all();
        }
    }

    /// Das nächste Fenster im Slot startet seine Sitzung neu (Kontowechsel). Jeder Versuch
    /// danach trägt dieselbe Zahl, der Server tut es also genau einmal.
    pub fn renew(&self, slot: &str) {
        let mut i = self.lock();
        if let Some(name) = i.slots.name_of(slot).map(String::from) {
            i.renews.insert(name, (unix_now() * 1000.0) as u64);
        }
    }

    pub fn cancel_renew(&self, slot: &str) {
        let mut i = self.lock();
        if let Some(name) = i.slots.name_of(slot).map(String::from) {
            i.renews.remove(&name);
        }
    }

    /// Die Zahl für die Startangaben dieser Sitzung; 0 = kein Neustart verlangt.
    pub fn renewal(&self, name: &str) -> u64 {
        self.lock().renews.get(name).copied().unwrap_or(0)
    }
}
