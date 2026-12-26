//! Unter welchem Konto ein Agent läuft, unter welchem er laufen soll, und wann er umzieht.
//!
//! * Ziel = das Konto, auf das er festgelegt ist, sonst der Standard.
//! * Läuft = das Konto, unter dem sein claude gestartet wurde (`slot_account.json`).
//! * Weichen beide ab, zieht der Agent um: sein Fenster geht unter dem anderen Konto neu
//!   auf und setzt die Session fort. Das geht nur, wenn er gerade nichts tut. Mitten in
//!   einer Antwort oder vor einer Rückfrage beendet, ginge Arbeit verloren; bis dahin
//!   steht auf der Kachel, wohin er nach der Antwort geht.
//! * Ist das laufende Konto fällig (`account_choice::Standing::due`), wartet der Umzug nicht
//!   auf Unteragenten ([`after_helpers_prompt`]) und auf die Hauptantwort höchstens
//!   `account_settle::DUE_REPLY_WAIT_S` ([`after_cut_prompt`]): dort scheitern bald die Anfragen.
//! * Ändert sich das Ziel zurück, bevor der Umzug lief, passiert nichts: gerechnet wird in
//!   jedem Takt neu, gemerkt wird kein Auftrag.

use crate::accounts::{Account, SlotAccount, resolve};
use crate::agent_flags::valid_session;
use crate::field::text;
use crate::i18n::Lang;
use crate::slot_state::SlotState;
use crate::view::Status;

/// Konto eines Agenten, auf Konten abgebildet, die es gibt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentAccount {
    /// Unter diesem Konto läuft sein claude.
    pub running: String,
    /// Unter diesem soll er laufen.
    pub target: String,
    pub pinned: bool,
}

impl AgentAccount {
    pub fn moving(&self) -> bool {
        self.running != self.target
    }
}

/// Läuft und Ziel eines Agenten. Ein Konto, das es nicht mehr gibt, zählt als Hauptkonto
/// (auch als Ziel einer Festlegung).
pub fn agent_account(entry: Option<&SlotAccount>, default: &str, accounts: &[Account]) -> AgentAccount {
    let known = |id: &str| resolve(accounts, id).id.clone();
    let running = known(entry.map_or(crate::accounts::MAIN, |e| e.account.as_str()));
    let pin = entry.and_then(SlotAccount::pin);
    AgentAccount { running, target: known(pin.unwrap_or(default)), pinned: pin.is_some() }
}

/// Ist die Antwort des Agenten zu Ende? Nur dann darf sein Fenster neu aufgehen: fertig
/// (auch ungelesen) oder untätig; nicht, solange er denkt, auf eine Freigabe wartet oder
/// sein Fenster getrennt ist.
pub fn turn_over(status: Status) -> bool {
    matches!(status, Status::Idle | Status::Done | Status::None)
}

/// Die Session, mit der ein umziehender Agent fortgesetzt wird; `None` = frisch starten.
///
/// Eine Session-ID steht schon nach dem Start in der Zustandsdatei, ein Transcript gibt es
/// aber erst nach der ersten Nachricht, und `claude --resume` scheitert ohne. Darum zählt
/// die ID nur, wenn das gemeldete Transcript Inhalt hat (`has_content`), oder, bei
/// Meldungen ohne Transcript-Pfad (ältere Hooks), wenn schon eine Frage gestellt wurde.
pub fn resumable_session(st: Option<&SlotState>, has_content: impl Fn(&str) -> bool) -> Option<String> {
    let st = st?;
    let sid = text(st.get("session_id")).filter(|s| valid_session(s))?.trim().to_string();
    let spoken = match text(st.get("transcript")) {
        Some(path) => has_content(path),
        None => text(st.get("prompt")).is_some(),
    };
    spoken.then_some(sid)
}

/// Den Eintrag eines Slots nach einer Wahl im Menü: `pin` = festlegen auf dieses Konto,
/// `None` = dem Standard folgen. `None` als Ergebnis = kein Eintrag nötig (Hauptkonto,
/// nicht festgelegt).
pub fn with_pin(entry: Option<&SlotAccount>, pin: Option<&str>) -> Option<SlotAccount> {
    let account = entry.map_or(crate::accounts::MAIN, |e| e.account.as_str()).to_string();
    let next = match pin {
        Some(id) => SlotAccount { pin_to: (id != account).then(|| id.to_string()), account, pinned: true },
        None => SlotAccount { account, pinned: false, pin_to: None },
    };
    keep(next)
}

/// Den Eintrag nach einem Umzug: der Agent läuft jetzt unter `account`.
pub fn after_move(entry: Option<&SlotAccount>, account: &str) -> Option<SlotAccount> {
    keep(SlotAccount { account: account.to_string(), pinned: entry.is_some_and(|e| e.pinned), pin_to: None })
}

/// Den Eintrag nach einem Umzug, der nie stattfand (das Deck endete, bevor die alte Shell
/// beendet war): er läuft weiter unter `from`, eine Festlegung bleibt und gilt weiter.
pub fn move_undone(entry: Option<&SlotAccount>, from: &str) -> Option<SlotAccount> {
    let pin = entry.and_then(SlotAccount::pin).map(String::from);
    keep(SlotAccount { account: from.to_string(), pinned: pin.is_some(), pin_to: pin.filter(|p| p != from) })
}

/// Den Eintrag eines neuen Agenten unter `account`.
pub fn fresh(account: &str) -> Option<SlotAccount> {
    keep(SlotAccount { account: account.to_string(), pinned: false, pin_to: None })
}

/// Eine Festlegung auf ein entferntes Konto lösen; der Agent folgt wieder dem Standard.
pub fn without_pin_to(entry: &SlotAccount, removed: &str) -> Option<SlotAccount> {
    if entry.pin() != Some(removed) {
        return keep(entry.clone());
    }
    keep(SlotAccount { account: entry.account.clone(), pinned: false, pin_to: None })
}

fn keep(e: SlotAccount) -> Option<SlotAccount> {
    (e.pinned || e.account != crate::accounts::MAIN).then_some(e)
}

// Ein abgebrochener Unteragent lässt sich nach `--resume` per SendMessage mit seinem Verlauf
// weiterführen (Claude Code 2.1.352); ein neu gestarteter finge von vorn an.
macro_rules! resume_helpers_de {
    () => {
        "Setze jeden unterbrochenen Unteragenten per SendMessage an seine Agent-Id fort, er behält seinen Verlauf. Starte für dieselbe Arbeit keinen neuen. Hintergrundbefehle sind beendet und müssen bei Bedarf neu gestartet werden."
    };
}
macro_rules! resume_helpers_en {
    () => {
        "Continue each interrupted subagent with SendMessage to its agent ID, it keeps its history. Do not start a new one for the same work. Background commands have ended and must be restarted if needed."
    };
}

/// Anstoß für einen Agenten, dessen Antwort am Limit endete und der nun unter einem anderen
/// Konto fortgesetzt wird: ohne ihn stünde er dort still, bis jemand „weiter“ schreibt.
pub fn after_limit_prompt(lang: Lang) -> &'static str {
    lang.l(
        concat!(
            "Dein Konto war am Limit, das Agent Deck hat die Sitzung unter einem anderen Konto fortgesetzt. Mach dort weiter, wo du aufgehört hast. Unteragenten, die am Limit mit Fehler endeten, gelten als unterbrochen. ",
            resume_helpers_de!()
        ),
        concat!(
            "Your account hit its limit, Agent Deck resumed the session under another account. Carry on where you left off. Subagents that ended with an error at the limit count as interrupted. ",
            resume_helpers_en!()
        ),
    )
}

/// Anstoß für einen Agenten, dessen Unteragenten der Umzug unterbrochen hat: auf ihre
/// Meldung wartete er sonst vergeblich.
pub fn after_helpers_prompt(lang: Lang) -> &'static str {
    lang.l(
        concat!("Das Agent Deck hat die Sitzung unter einem anderen Konto fortgesetzt. Laufende Unteragenten wurden dabei unterbrochen. ", resume_helpers_de!()),
        concat!("Agent Deck resumed the session under another account. Running subagents were interrupted. ", resume_helpers_en!()),
    )
}

/// Anstoß für einen Agenten, dessen Antwort der Umzug unterbrochen hat (fälliges Konto, die
/// Antwort lief länger als `account_settle::DUE_REPLY_WAIT_S`).
pub fn after_cut_prompt(lang: Lang) -> &'static str {
    lang.l(
        concat!(
            "Das Agent Deck hat die Sitzung unter einem anderen Konto fortgesetzt, deine laufende Antwort wurde dabei unterbrochen. Mach dort weiter, wo du aufgehört hast. ",
            resume_helpers_de!()
        ),
        concat!(
            "Agent Deck resumed the session under another account, your running reply was interrupted. Carry on where you left off. ",
            resume_helpers_en!()
        ),
    )
}

/// Ist das einer der Anstöße, die das Deck selbst eintippt?
pub fn is_deck_prompt(text: &str) -> bool {
    ["Dein Konto war am Limit, das Agent Deck ", "Dein Modell war an seinem Wochenlimit, das Agent Deck ", "Das Agent Deck hat die Sitzung ", "Your account hit its limit, Agent Deck ", "Your model hit its weekly limit, Agent Deck ", "Agent Deck resumed the session ", "Agent Deck moved the session "]
        .iter()
        .any(|p| text.starts_with(p))
}

/// Anstoß nach einem Umzug auf den Server, bei dem der Chat ruhte, aber Arbeiter mitkamen:
/// was auf sie wartete, endete mit dem alten Fenster.
pub fn after_crew_prompt(lang: Lang) -> &'static str {
    lang.l(
        "Das Agent Deck hat die Sitzung mit ihren Arbeitern auf den Server umgezogen, sie arbeiten dort weiter. Hast du auf sie gewartet, warte neu, im Hintergrund mit `deck-worker wait <name>`. Sonst ist nichts zu tun.",
        "Agent Deck moved the session and its workers to the server, they carry on there. If you were waiting for them, wait again in the background with `deck-worker wait <name>`. Otherwise there is nothing to do.",
    )
}

/// Anstoß nach „Sofort auf den Server umziehen“ mitten in der Arbeit.
pub fn after_server_prompt(lang: Lang) -> &'static str {
    lang.l(
        concat!(
            "Das Agent Deck hat die Sitzung auf den Server umgezogen, deine Arbeit wurde dabei unterbrochen. Mach dort weiter, wo du aufgehört hast. ",
            resume_helpers_de!()
        ),
        concat!(
            "Agent Deck moved the session to the server, your work was interrupted. Carry on where you left off. ",
            resume_helpers_en!()
        ),
    )
}

/// Anstoß nach einem Neustart am selben Konto mit anderem Modell (`model_limit`): die
/// Texte oben sprächen von einem anderen Konto. `at_limit` = die Antwort endete am Limit
/// des Modells, sonst unterbrach der Neustart Antwort oder Unteragenten.
pub fn model_restart_prompt(at_limit: bool, lang: Lang) -> &'static str {
    match at_limit {
        true => lang.l(
            concat!(
                "Dein Modell war an seinem Wochenlimit, das Agent Deck hat die Sitzung auf demselben Konto mit einem anderen Modell fortgesetzt. Mach dort weiter, wo du aufgehört hast. Unteragenten, die am Limit mit Fehler endeten, gelten als unterbrochen. ",
                resume_helpers_de!()
            ),
            concat!(
                "Your model hit its weekly limit, Agent Deck resumed the session on the same account with another model. Carry on where you left off. Subagents that ended with an error at the limit count as interrupted. ",
                resume_helpers_en!()
            ),
        ),
        false => lang.l(
            concat!(
                "Das Agent Deck hat die Sitzung auf demselben Konto mit einem anderen Modell fortgesetzt, deine laufende Antwort oder deine Unteragenten wurden dabei unterbrochen. Mach dort weiter, wo du aufgehört hast. ",
                resume_helpers_de!()
            ),
            concat!(
                "Agent Deck resumed the session on the same account with another model, your running reply or subagents were interrupted. Carry on where you left off. ",
                resume_helpers_en!()
            ),
        ),
    }
}
