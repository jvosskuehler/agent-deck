//! Eine Zeile aus `claude -p --output-format stream-json` als Ereignis.
//!
//! Gelesen wird nur, was der Aufseher braucht. Texte der Antworten kommen allein aus dem
//! `result` und gehen nur in die Ergebnisdatei, nie in ein Protokoll.

use serde_json::Value;

use crate::claude::usage_live::Live;
use crate::field::{flag, text};

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Init { session_id: String },
    /// `doing` = Tätigkeit in Worten ([`super::doing`]), wenn ein Werkzeug darin steht;
    /// `tools` = so viele Werkzeuge beginnen damit. Die eines Unteragenten zählen nicht.
    Assistant { doing: Option<String>, tools: usize },
    /// So viele Werkzeuge der Sitzung selbst sind fertig.
    ToolsDone(usize),
    Result { is_error: bool, subtype: String, text: String },
    RateLimit(Live),
    /// Wie viele Hintergrundaufgaben gerade laufen (`background_tasks_changed`).
    Background { running: usize },
    /// Eine Aufgabe der Sitzung selbst ist fertig; Claude Code beginnt danach eine neue Runde.
    TaskDone,
    Other(String),
}

impl Event {
    /// Kurzname fürs Ereignisprotokoll und `last_event` im Zustand.
    pub fn kind(&self) -> String {
        match self {
            Event::Init { .. } => "init".into(),
            Event::Assistant { .. } => "assistant".into(),
            Event::ToolsDone(_) => "user".into(),
            Event::Result { .. } => "result".into(),
            Event::RateLimit(_) => "rate_limit".into(),
            Event::Background { .. } => "background_tasks_changed".into(),
            Event::TaskDone => "task_notification".into(),
            Event::Other(kind) => kind.clone(),
        }
    }
}

/// Wie viele Blöcke dieser Art eine Zeile der Sitzung selbst enthält.
fn blocks(v: &Value, kind: &str) -> usize {
    if text(v.get("parent_tool_use_id")).is_some() {
        return 0;
    }
    let content = v.get("message").and_then(|m| m.get("content")).and_then(Value::as_array);
    content.map_or(0, |c| c.iter().filter(|b| text(b.get("type")) == Some(kind)).count())
}

/// Eine Zeile lesen; keine JSON-Zeile oder ohne `type` = `None`.
pub fn parse(line: &str, now: f64) -> Option<Event> {
    let v: Value = serde_json::from_str(line.trim()).ok()?;
    let kind = text(v.get("type"))?;
    let subtype = text(v.get("subtype")).unwrap_or("");
    Some(match (kind, subtype) {
        ("system", "init") => Event::Init { session_id: text(v.get("session_id"))?.to_string() },
        ("assistant", _) => Event::Assistant { doing: super::doing::doing(&v), tools: blocks(&v, "tool_use") },
        ("user", _) if blocks(&v, "tool_result") > 0 => Event::ToolsDone(blocks(&v, "tool_result")),
        ("result", _) => Event::Result {
            is_error: flag(v.get("is_error")),
            subtype: subtype.to_string(),
            text: text(v.get("result")).unwrap_or("").to_string(),
        },
        ("rate_limit_event", _) => match v.get("rate_limit_info").and_then(|i| Live::from_event(i, now)) {
            Some(live) => Event::RateLimit(live),
            None => Event::Other("rate_limit_event".into()),
        },
        ("system", "background_tasks_changed") => {
            Event::Background { running: v.get("tasks").and_then(Value::as_array).map_or(0, Vec::len) }
        }
        ("system", "task_notification") if !flag(v.get("owned_by_subagent")) => Event::TaskDone,
        ("system", sub) if !sub.is_empty() => Event::Other(format!("system/{sub}")),
        (other, _) => Event::Other(other.to_string()),
    })
}
