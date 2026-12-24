//! Was eine ruhende Kachel statt „idle“ zeigt: Arbeiter und Subagents, die für den Chat
//! noch laufen, oder eine Frage, die `claude` schon vor seiner ersten Meldung stellt.
//!
//! Nur Anzeige, zuletzt über die fertige Ansicht gelegt: Umzüge auf ein anderes Konto und
//! das Abbild der Chats richten sich nach dem eigenen Status, sonst hielte ein Arbeiter,
//! der Stunden läuft, seinen Chat auf einem vollen Konto fest.

use std::collections::HashMap;

use serde_json::Value;

use crate::deck_view::StatusMemory;
use crate::field::number;
use crate::i18n::{Lang, status_label};
use crate::slot_state::SlotState;
use crate::view::{DeckView, Status};
use crate::worker::record::{Phase, WorkerRecord};

/// Feld der Zustandsdatei: so viele Subagents liefen am Ende der letzten Antwort weiter.
pub const SUBAGENTS: &str = "subagents";
/// Länger (s) ohne Meldung glaubt das Deck die Zahl nicht mehr: Wer einen Subagent von
/// Hand abbricht oder den Chat neu startet, löst keine Meldung aus.
const SUBAGENTS_MAX_S: f64 = 3600.0;
/// So lange (s) darf `claude` bis zur ersten Meldung brauchen. Danach steht es vor einer
/// Frage, die vor allen Hooks kommt (Ordner vertrauen, Bypass erlauben, anmelden).
pub const SILENT_START_S: f64 = 20.0;

/// Was für einen Chat gerade im Hintergrund läuft oder ansteht.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Behind {
    pub running: usize,
    /// Arbeiter, die auf einen Platz, einen Vorgänger oder ein Konto warten.
    pub queued: usize,
    pub subagents: usize,
    /// Das Fenster steht, aber `claude` hat sich noch nie gemeldet.
    pub silent_start: bool,
}

/// Die Subagents aus den `background_tasks` des Stop-Hooks. Shells zählen nicht: ein
/// Dev-Server läuft den ganzen Tag, ohne dass der Chat noch etwas täte.
pub fn count_subagents(tasks: &Value) -> usize {
    let is = |t: &Value, k: &str, v: &str| t.get(k).and_then(Value::as_str) == Some(v);
    tasks.as_array().map_or(0, |a| a.iter().filter(|t| is(t, "type", "subagent") && is(t, "status", "running")).count())
}

/// Subagents laut Zustandsdatei, solange die Meldung nicht zu alt ist.
pub fn subagents(st: Option<&SlotState>, now: f64) -> usize {
    st.filter(|s| now - number(s.get("ts")).unwrap_or(0.0) <= SUBAGENTS_MAX_S)
        .and_then(|s| s.get(SUBAGENTS)?.as_u64())
        .unwrap_or(0) as usize
}

/// Laufende und wartende Arbeiter eines Chats, erkannt wie in der Zeile unter der Eingabe:
/// an der Sitzung oder, nach `/clear` und Umzug, am Fenster.
pub fn workers(all: &[WorkerRecord], session: &str, shell: &str) -> (usize, usize) {
    let same = |a: &Option<String>, b: &str| !b.is_empty() && a.as_deref() == Some(b);
    let mine = || all.iter().filter(|w| same(&w.owner.session, session) || same(&w.owner.shell, shell));
    let running = mine().filter(|w| matches!(w.phase, Phase::Running | Phase::Starting)).count();
    let queued = mine().filter(|w| matches!(w.phase, Phase::Queued | Phase::Waiting)).count();
    (running, queued)
}

/// Status und Text einer ruhenden Kachel; `None` = es bleibt bei „idle“.
fn shown(b: Behind, lang: Lang) -> Option<(Status, String)> {
    let count = |n: usize, one: (&str, &str), many: (&str, &str)| {
        let (de, en) = if n == 1 { one } else { many };
        format!("{n} {}", lang.l(de, en))
    };
    let worker = (("Arbeiter", "worker"), ("Arbeiter", "workers"));
    if b.silent_start {
        return Some((Status::Waiting, status_label(lang, "waiting").to_string()));
    }
    let workers = b.running + b.queued;
    if b.running + b.subagents > 0 {
        let text = if workers == 0 { count(b.subagents, ("Subagent", "subagent"), ("Subagents", "subagents")) } else { count(workers + b.subagents, worker.0, worker.1) };
        return Some((Status::Thinking, text));
    }
    (workers > 0).then(|| (Status::Idle, format!("{} {}", count(workers, worker.0, worker.1), if workers == 1 { lang.l("wartet", "waiting") } else { lang.l("warten", "waiting") })))
}

/// Die ruhenden Kacheln der Ansicht ergänzen. Eine Kachel, die schon etwas anderes sagt
/// („ungelesen“, „wechselt zu …“, „Server getrennt“), bleibt, wie sie ist.
pub fn apply(view: &mut DeckView, behind: &HashMap<String, Behind>, memory: &mut StatusMemory, now: f64, lang: Lang) {
    let idle = status_label(lang, "idle");
    for t in view.blocks.iter_mut().flat_map(|b| b.tiles.iter_mut()) {
        let new = (t.status == Status::Idle && t.status_label == idle).then(|| behind.get(&t.slot).and_then(|b| shown(*b, lang))).flatten();
        let since = memory.observe(&t.slot, new.as_ref().map_or(t.status, |(s, _)| *s), now);
        let Some((status, text)) = new else { continue };
        if status != t.status {
            t.status_changed_at = since;
        }
        (t.status, t.status_label) = (status, text);
        view.urgent = match (view.urgent, status) {
            (_, Status::Waiting) => Some(Status::Waiting),
            (None, Status::Thinking) => Some(Status::Thinking),
            (u, _) => u,
        };
    }
}
