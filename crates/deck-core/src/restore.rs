//! Chats nach einem Neustart des Rechners wiederherstellen: das Abbild der offenen Chats.
//!
//! Das Deck hält in `restore.json` (App-Ordner) fest, welche Chats offen sind: je Chat
//! Session, Ordner, Konto, Block, Platz, Ablage-Seite, effort/mode, Umgebung, letzter
//! Status und die Shell (PID und Startzeit wie in `.wtpid`). Startet das Deck in einer
//! neuen Sitzung von Windows, öffnet es die Chats wieder (`restore_plan`).
//!
//! Herunterfahren beendet die Fenster, während das Deck noch lebt, und wer eben auf
//! „Herunterfahren“ geklickt hat, sieht für `crash_resume` aus wie jemand, der seine
//! Fenster selbst schließt. Darum friert das Sitzungsende das Abbild ein
//! ([`Tracker::freeze`]), und ein Chat, den der Nutzer per Fensterkreuz schließt, bleibt
//! noch [`CLOSE_GRACE_S`] im Abbild. Kommt die Meldung vom Sitzungsende nicht an (Windows
//! beendet das Deck vorher), ist er nach dem Neustart also noch da. Über die Kachel
//! Geschlossenes verschwindet sofort: das war sicher der Nutzer.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::accounts::SlotAccount;
use crate::crash_resume::{Ended, Verdict};
use crate::standby::Side;
use crate::wt::filetime_unix;

/// Datei im App-Ordner.
pub const FILE: &str = "restore.json";
pub const VERSION: u32 = 1;
/// So lange bleibt ein per Fensterkreuz geschlossener Chat im Abbild, falls gleich das
/// Sitzungsende folgt (Windows schließt die Fenster oft vor dem Deck).
pub const CLOSE_GRACE_S: f64 = 45.0;
/// Bei gemeldetem Sitzungsende: so kurz davor geschlossen zählt als vom Herunterfahren
/// beendet, nicht als selbst geschlossen.
pub const NEAR_END_S: f64 = 15.0;
/// Systemstart, Anmeldung und Prozessstart kommen aus verschiedenen Uhren-Abfragen.
pub const CLOCK_SLACK_S: f64 = 5.0;
/// Die Startzeit von Windows wird aus Uhr minus Laufzeit errechnet; stellt sich die Uhr
/// nach dem Start nach, wandert sie ein wenig.
pub const BOOT_SLACK_S: f64 = 120.0;
/// Ein eingefrorenes Abbild, dessen Sitzung doch weiterlief (Herunterfahren
/// abgebrochen), taut nach dieser Zeit wieder auf.
pub const FREEZE_MAX_S: f64 = 120.0;

/// Die Sitzung von Windows, in der das Deck läuft (Unix-Sekunden, 0 = unbekannt).
/// Schnellstart ändert die Startzeit nicht, die Anmeldung aber schon.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionKey {
    #[serde(default)]
    pub boot: f64,
    #[serde(default)]
    pub logon: f64,
}

impl SessionKey {
    /// Neuer Systemstart oder neue Anmeldung seit `earlier`?
    pub fn differs_from(&self, earlier: &SessionKey) -> bool {
        let known = |a: f64, b: f64| a > 0.0 && b > 0.0;
        (known(self.boot, earlier.boot) && (self.boot - earlier.boot).abs() > BOOT_SLACK_S)
            || (known(self.logon, earlier.logon) && (self.logon - earlier.logon).abs() > CLOCK_SLACK_S)
    }

    /// Begann diese Sitzung erst nach `t`? Was vor ihr lief, gehörte zu einer früheren.
    pub fn began_after(&self, t: f64) -> bool {
        let start = self.logon.max(self.boot);
        start > 0.0 && t > 0.0 && t < start - CLOCK_SLACK_S
    }
}

/// Die Pane-Shell eines Chats, wie in `.wtpid` (`created` als FILETIME).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shell {
    pub pid: u32,
    pub created: i64,
}

impl Shell {
    pub fn started(&self) -> f64 {
        filetime_unix(self.created)
    }
}

/// Wo der Chat lief (`deck_core::wsl::AgentEnv`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Env {
    #[default]
    Windows,
    Wsl,
}

/// Ein offener Chat im Abbild.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Chat {
    pub slot: String,
    /// Fortsetzbare Session; leer = noch kein Gespräch, kommt frisch wieder.
    #[serde(default)]
    pub session_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    /// Buchstabe des Blocks.
    pub block: String,
    /// Platz in der Reihenfolge des Blocks (ab 0, wie die Kacheln im Deck).
    #[serde(default)]
    pub pos: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub side: Option<Side>,
    /// Konto wie in `slot_account.json`; fehlt = Hauptkonto, nicht festgelegt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<SlotAccount>,
    /// Modell-Id, mit der er lief; fehlt = das Modell neuer Agenten.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    #[serde(default)]
    pub env: Env,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shell: Option<Shell>,
    /// Per Fensterkreuz geschlossen (Unix-Sekunden); bleibt [`CLOSE_GRACE_S`] stehen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closed_at: Option<f64>,
    /// Wird gerade wiederhergestellt: auch ein Neustart des Decks mittendrin holt ihn noch.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub restoring: bool,
    /// Starb ohne den Nutzer (mit anderen zugleich, beim Herunterfahren, unbeobachtet):
    /// bleibt bis zum nächsten Start im Abbild.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub kept: bool,
}

/// Der Inhalt von `restore.json`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    #[serde(default)]
    pub version: u32,
    /// Die Sitzung des Decks, das zuletzt geschrieben hat.
    #[serde(default)]
    pub session: SessionKey,
    /// Sitzungsende gemeldet (Unix-Sekunden): seitdem ist nichts mehr ausgetragen worden.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frozen_at: Option<f64>,
    #[serde(default)]
    pub chats: Vec<Chat>,
}

impl Snapshot {
    /// Tolerant: fehlt, kaputt oder fremde Version = leer; ein unlesbarer Chat fällt allein heraus.
    pub fn load(v: Option<Value>) -> Snapshot {
        let Some(Value::Object(mut m)) = v else { return Snapshot::default() };
        if m.get("version").and_then(Value::as_u64) != Some(u64::from(VERSION)) {
            return Snapshot::default();
        }
        let chats: Vec<Chat> = match m.remove("chats") {
            Some(Value::Array(a)) => a.into_iter().filter_map(|c| serde_json::from_value::<Chat>(c).ok()).filter(|c| !c.slot.is_empty()).collect(),
            _ => Vec::new(),
        };
        let mut snap: Snapshot = serde_json::from_value(Value::Object(m)).unwrap_or_default();
        snap.chats = chats;
        snap
    }

    pub fn to_value(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }

    pub fn chat(&self, slot: &str) -> Option<&Chat> {
        self.chats.iter().find(|c| c.slot == slot)
    }
}

/// Hält das Abbild über die Takte und sagt, wann es in die Datei muss.
#[derive(Debug, Default)]
pub struct Tracker {
    snap: Snapshot,
    written: Option<Value>,
}

impl Tracker {
    /// Mit dem Stand der Datei beginnen; derselbe Inhalt wird nicht noch einmal geschrieben.
    pub fn new(snap: Snapshot) -> Tracker {
        let written = Some(snap.to_value());
        Tracker { snap, written }
    }

    pub fn snapshot(&self) -> &Snapshot {
        &self.snap
    }

    pub fn frozen(&self) -> bool {
        self.snap.frozen_at.is_some()
    }

    /// Den Stand eines Takts übernehmen. `live` = offene Chats mit dem, was der Takt über
    /// sie weiß; fehlende Felder kommen aus dem letzten Abbild, solange es dieselbe Shell
    /// ist (oder der Chat eben wiederhergestellt wurde). `held` = Slots ohne Shell, die
    /// gleich wiederkommen (Fortsetzen, Wiederherstellen, Kontowechsel): sie bleiben, wie
    /// sie waren. Eingefroren ändert sich nichts.
    pub fn observe(&mut self, session: SessionKey, live: Vec<Chat>, held: &BTreeSet<String>, now: f64) {
        // Auftauen nur, wenn ein Agent lebt: hält ein anderes Programm das Herunterfahren
        // länger auf, sind alle Fenster schon zu, und das Abbild muss bleiben.
        if let Some(t) = self.snap.frozen_at {
            if now - t < FREEZE_MAX_S || live.is_empty() {
                return;
            }
            self.thaw();
        }
        let prev = std::mem::take(&mut self.snap.chats);
        let mut open: Vec<(Chat, bool)> = live
            .into_iter()
            .map(|c| {
                let p = prev.iter().find(|p| p.slot == c.slot);
                merge(c, p)
            })
            .collect();
        let mut dead: Vec<Chat> = prev
            .into_iter()
            .filter(|p| {
                let live = open.iter().any(|(c, _)| c.slot == p.slot);
                let lingering = p.closed_at.is_some_and(|t| now - t < CLOSE_GRACE_S);
                !live && (held.contains(&p.slot) || lingering || p.kept)
            })
            .collect();
        one_slot_per_session(&mut open, &mut dead);
        let mut chats: Vec<Chat> = open.into_iter().map(|(c, _)| c).collect();
        chats.extend(dead);
        chats.sort_by(|a, b| (a.block.as_str(), a.pos, a.slot.as_str()).cmp(&(b.block.as_str(), b.pos, b.slot.as_str())));
        self.snap = Snapshot { version: VERSION, session, frozen_at: None, chats };
    }

    /// Per Fensterkreuz geschlossen: erst nach [`CLOSE_GRACE_S`] austragen.
    pub fn closed_by_user(&mut self, slot: &str, now: f64) {
        if self.frozen() {
            return;
        }
        if let Some(c) = self.snap.chats.iter_mut().find(|c| c.slot == slot) {
            c.closed_at.get_or_insert(now);
        }
    }

    /// Diese Chats werden gerade wiederhergestellt.
    pub fn mark_restoring(&mut self, chats: &[Chat]) {
        for c in chats {
            let mut c = c.clone();
            c.restoring = true;
            c.closed_at = None;
            self.snap.chats.retain(|x| x.slot != c.slot);
            self.snap.chats.push(c);
        }
    }

    /// Ein wiederhergestellter Chat ging unter einem anderen Namen auf: sein Eintrag zieht
    /// mit, damit ein fremder Agent unter dem alten Namen nicht dessen Session erbt.
    pub fn launched_as(&mut self, old: &str, new: &str) {
        if old == new || !self.snap.chats.iter().any(|c| c.slot == old && c.restoring) {
            return;
        }
        self.snap.chats.retain(|c| c.slot != new);
        if let Some(c) = self.snap.chats.iter_mut().find(|c| c.slot == old) {
            c.slot = new.to_string();
        }
    }

    /// Starb ohne den Nutzer ([`after_end`]): bis zum nächsten Start im Abbild halten.
    pub fn keep(&mut self, slot: &str) {
        if let Some(c) = self.snap.chats.iter_mut().find(|c| c.slot == slot) {
            c.kept = true;
            c.closed_at = None;
        }
    }

    /// Beginn eines neuen Laufs: Einfrieren und Halten galten dem letzten, über dessen
    /// Chats `restore_plan::decide` schon entschieden hat.
    pub fn start_run(&mut self) {
        self.snap.frozen_at = None;
        for c in &mut self.snap.chats {
            c.kept = false;
        }
    }

    /// Sitzungsende: ab jetzt wird nichts mehr ausgetragen.
    pub fn freeze(&mut self, now: f64) {
        self.snap.frozen_at.get_or_insert(now);
    }

    /// Das Sitzungsende wurde abgebrochen. Wer während des Einfrierens starb, schloss
    /// Windows, nicht der Nutzer: er bleibt bis zum nächsten Start gemerkt.
    pub fn thaw(&mut self) {
        self.snap.frozen_at = None;
        for c in self.snap.chats.iter_mut().filter(|c| c.closed_at.is_none()) {
            c.kept = true;
        }
    }

    /// Was in die Datei soll, wenn es sich seit dem letzten Schreiben geändert hat.
    pub fn take_write(&mut self) -> Option<Value> {
        let v = self.snap.to_value();
        if self.written.as_ref() == Some(&v) {
            return None;
        }
        self.written = Some(v.clone());
        Some(v)
    }

    /// Das Schreiben ging schief: beim nächsten Mal noch einmal versuchen.
    pub fn write_failed(&mut self) {
        self.written = None;
    }
}

/// Ein offener Chat, ergänzt um das, was der Takt nicht weiß (nach `--resume` meldet kein
/// Hook die Session neu). Nur aus demselben Chat: ein neuer im recycelten Slot erbt nichts.
/// Dazu, ob die Session geerbt ist.
fn merge(mut fresh: Chat, prev: Option<&Chat>) -> (Chat, bool) {
    let Some(p) = prev.filter(|p| p.restoring || (p.shell.is_some() && p.shell == fresh.shell)) else { return (fresh, false) };
    let inherited = fresh.session_id.is_empty() && !p.session_id.is_empty();
    if inherited {
        fresh.session_id = p.session_id.clone();
    }
    fresh.cwd = fresh.cwd.or_else(|| p.cwd.clone());
    fresh.effort = fresh.effort.or_else(|| p.effort.clone());
    fresh.mode = fresh.mode.or_else(|| p.mode.clone());
    fresh.status = fresh.status.or_else(|| p.status.clone());
    (fresh, inherited)
}

/// Eine Session gehört höchstens einem Slot, sonst ginge sie beim nächsten Neustart
/// zweimal auf. Unter den offenen behält sie, wer sie selbst meldet, dann die ältere
/// Shell; ein toter Eintrag neben einem offenen Fenster derselben Session fällt heraus.
fn one_slot_per_session(open: &mut [(Chat, bool)], dead: &mut Vec<Chat>) {
    let mut order: Vec<usize> = (0..open.len()).collect();
    order.sort_by_key(|&i| (open[i].1, open[i].0.shell.map_or(i64::MAX, |s| s.created)));
    let mut owned = std::collections::HashSet::new();
    for i in order {
        let c = &mut open[i].0;
        if !c.session_id.is_empty() && !owned.insert(c.session_id.clone()) {
            c.session_id.clear();
        }
    }
    dead.retain(|c| c.session_id.is_empty() || owned.insert(c.session_id.clone()));
}

/// Was das Abbild mit einem Chat tut, dessen Shell ohne das Deck starb.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AfterEnd {
    /// Nichts weiter: vom Deck geschlossen, beim Start schon tot oder gleich fortgesetzt.
    Forget,
    /// Selbst geschlossen: noch [`CLOSE_GRACE_S`] im Abbild, falls das Herunterfahren folgt.
    Grace,
    /// Bis zum nächsten Start halten ([`Tracker::keep`]).
    Keep,
}

/// Starben mehrere Shells im selben Takt? Ein Fenster schließt der Nutzer einzeln; alle auf
/// einmal schließt Windows (Herunterfahren, dessen Meldung noch aussteht) oder ein Absturz.
pub fn died_together(ended: &[Ended]) -> bool {
    ended.iter().filter(|e| !e.by_deck && !e.at_start).count() >= 2
}

/// Nur ein einzeln per Fensterkreuz geschlossener Chat verlässt das Abbild nach der Frist.
/// Was ohne den Nutzer starb und nicht fortgesetzt wird (kein Gespräch, Block weg, zu oft),
/// kommt nach einem Neustart wieder.
pub fn after_end(v: &Verdict, together: bool) -> AfterEnd {
    match v {
        Verdict::UserActive(_) if together => AfterEnd::Keep,
        Verdict::UserActive(_) => AfterEnd::Grace,
        Verdict::NoSession | Verdict::NoBlock | Verdict::TooOften => AfterEnd::Keep,
        Verdict::ByDeck | Verdict::AtStart | Verdict::Resume(_) => AfterEnd::Forget,
    }
}

#[cfg(test)]
#[path = "restore_tests.rs"]
mod tests;
