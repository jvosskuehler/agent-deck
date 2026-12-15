//! Was bei einem Agenten gerade im Hintergrund läuft, gelesen aus seinem Transcript.
//!
//! Der Agent muss dafür nichts tun: Claude Code schreibt jeden Hintergrundbefehl und jeden
//! Unteragenten selbst ins Transcript (gemessen mit 2.1.x, November 2026):
//!
//! - Start eines Befehls: `tool_use` `Bash`/`PowerShell`, danach ein `tool_result`, dessen
//!   `toolUseResult.backgroundTaskId` gesetzt ist. Das gilt auch ohne `run_in_background`:
//!   ein Befehl, der sein Zeitlimit reißt, wandert von selbst in den Hintergrund. Die
//!   Ausgabedatei steht nur im Text („Output is being written to: ….output“).
//! - `Monitor` meldet sich mit `toolUseResult.taskId` und zählt hier als Befehl.
//! - Unteragent: `tool_use` `Agent` (früher `Task`). Läuft er im Vordergrund, endet er mit
//!   seinem `tool_result`; im Hintergrund trägt das Ergebnis `isAsync` und `agentId`, und
//!   das Ende kommt wie bei Befehlen als Meldung.
//! - Ende: `<task-notification>` mit `<task-id>` und `<status>` (completed, failed,
//!   killed). Sie steht zuerst in einem Eintrag `queue-operation`, später als
//!   Nutzer-Eintrag oder Anhang. Ohne `<status>` ist es nur ein Zwischenstand (Monitor).
//!   `TaskStop` beendet ohne Meldung: sein Ergebnis trägt `task_id` und `task_type`.
//!
//! Gelesen wird nur das Ende der Datei. Ein Ende ohne bekannten Start zählt darum nicht,
//! und was vor dem gelesenen Stück begann und noch läuft, bleibt unsichtbar.

use std::collections::HashMap;

use serde_json::Value;

use crate::field::text;
use crate::isotime::parse_iso;
use crate::standby_view::StandbyBar;
use crate::text::{char_len, squash_ws, take_chars};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunKind {
    Shell,
    Agent,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Running {
    pub kind: RunKind,
    pub id: String,
    /// Die Beschreibung aus dem Aufruf, nie der Befehl selbst.
    pub label: String,
    /// Unix-Sekunden aus dem Zeitstempel des Eintrags.
    pub started: f64,
    /// Ausgabedatei eines Befehls.
    pub output: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Live {
    pub shells: Vec<Running>,
    pub agents: Vec<Running>,
    /// Unteragenten, die fertig wurden, seit der älteste noch laufende gestartet ist.
    pub agents_done: usize,
}

/// Höchstens so viele Zeilen „Was läuft“ zeigt die Karte.
pub const MAX_BARS: usize = 3;
/// Länge einer Beschriftung in Zeichen, mit „…“.
pub const LABEL_CHARS: usize = 34;

const NOTE_OPEN: &str = "<task-notification>";
const NOTE_CLOSE: &str = "</task-notification>";
const OUTPUT_MARK: &str = "Output is being written to: ";
const OUTPUT_END: &str = ".output";

#[derive(Clone, Copy, PartialEq)]
enum Tool {
    Shell,
    Monitor,
}

struct Call {
    tool: Tool,
    label: String,
    at: f64,
}

struct Entry {
    run: Running,
    /// Zeile, in der es losging (Reihenfolge, auch wenn Zeitstempel fehlen).
    seq: usize,
    /// Unteragent im Vordergrund: er hängt noch an seinem `tool_use`.
    inline: bool,
}

#[derive(Default)]
struct Scanner {
    /// Befehle, deren Ergebnis noch aussteht, je `tool_use`-Id.
    calls: HashMap<String, Call>,
    running: Vec<Entry>,
    /// Zeilen, in denen ein Unteragent fertig wurde.
    agent_ends: Vec<usize>,
    /// Beschriftungen beendeter Unteragenten, falls einer wieder aufgenommen wird.
    labels: HashMap<String, String>,
    seq: usize,
    clock: f64,
}

fn label_of(input: Option<&Value>) -> String {
    text(input.and_then(|i| i.get("description"))).map(squash_ws).unwrap_or_default()
}

fn tag<'a>(body: &'a str, name: &str) -> Option<&'a str> {
    let open = format!("<{name}>");
    let from = body.find(&open)? + open.len();
    let len = body[from..].find(&format!("</{name}>"))?;
    Some(body[from..from + len].trim())
}

/// Text eines `tool_result` (String oder Textblöcke).
fn result_text(content: Option<&Value>) -> String {
    match content {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(blocks)) => blocks.iter().filter_map(|b| text(b.get("text"))).collect::<Vec<_>>().join("\n"),
        _ => String::new(),
    }
}

fn output_path(result: &str) -> Option<String> {
    let rest = &result[result.find(OUTPUT_MARK)? + OUTPUT_MARK.len()..];
    // Der Pfad kann Leerzeichen enthalten (Benutzername): darum bis zur Endung lesen.
    let end = rest.find(OUTPUT_END).map(|i| i + OUTPUT_END.len()).or_else(|| rest.find(char::is_whitespace)).unwrap_or(rest.len());
    let path = rest[..end].trim();
    (!path.is_empty()).then(|| path.to_string())
}

impl Scanner {
    fn start(&mut self, kind: RunKind, id: &str, label: String, started: f64, output: Option<String>, inline: bool) {
        if self.running.iter().any(|e| e.run.id == id) {
            return;
        }
        self.running.push(Entry { run: Running { kind, id: id.to_string(), label, started, output }, seq: self.seq, inline });
    }

    fn finish(&mut self, id: &str) {
        let Some(i) = self.running.iter().position(|e| e.run.id == id) else { return };
        let e = self.running.remove(i);
        if e.run.kind == RunKind::Agent {
            self.agent_ends.push(self.seq);
            self.labels.insert(e.run.id, e.run.label);
        }
    }

    fn line(&mut self, line: &str) {
        let Ok(rec) = serde_json::from_str::<Value>(line) else { return };
        self.seq += 1;
        // Unteragenten haben eigene Befehle; sie gehören nicht zu diesem Verlauf.
        if rec.get("isSidechain").and_then(Value::as_bool) == Some(true) {
            return;
        }
        if let Some(ts) = text(rec.get("timestamp")).and_then(parse_iso) {
            self.clock = ts;
        }
        let content = rec.get("message").and_then(|m| m.get("content"));
        match rec.get("type").and_then(Value::as_str) {
            Some("assistant") => {
                for block in content.and_then(Value::as_array).into_iter().flatten() {
                    self.tool_use(block);
                }
            }
            Some("user") => match content {
                Some(Value::String(s)) => {
                    // Eine neue Eingabe gibt es erst, wenn kein Werkzeug mehr läuft: ein
                    // Unteragent im Vordergrund ohne Ergebnis wurde abgebrochen.
                    self.running.retain(|e| !e.inline);
                    self.calls.clear();
                    self.notes(s);
                }
                Some(Value::Array(blocks)) => {
                    for block in blocks.iter().filter(|b| b.get("type").and_then(Value::as_str) == Some("tool_result")) {
                        self.tool_result(block, rec.get("toolUseResult"));
                    }
                }
                _ => {}
            },
            Some("queue-operation") => self.notes(text(rec.get("content")).unwrap_or("")),
            Some("attachment") => self.notes(text(rec.get("attachment").and_then(|a| a.get("prompt"))).unwrap_or("")),
            _ => {}
        }
    }

    fn tool_use(&mut self, block: &Value) {
        if block.get("type").and_then(Value::as_str) != Some("tool_use") {
            return;
        }
        let (Some(id), Some(name)) = (text(block.get("id")), text(block.get("name"))) else { return };
        let label = label_of(block.get("input"));
        match name {
            "Bash" | "PowerShell" => drop(self.calls.insert(id.to_string(), Call { tool: Tool::Shell, label, at: self.clock })),
            "Monitor" => drop(self.calls.insert(id.to_string(), Call { tool: Tool::Monitor, label, at: self.clock })),
            "Agent" | "Task" => self.start(RunKind::Agent, id, label, self.clock, None, true),
            _ => {}
        }
    }

    fn tool_result(&mut self, block: &Value, result: Option<&Value>) {
        let Some(use_id) = text(block.get("tool_use_id")) else { return };
        let call = self.calls.remove(use_id);
        let field = |key: &str| text(result.and_then(|r| r.get(key))).filter(|s| !s.is_empty());
        if let Some(task) = field("backgroundTaskId") {
            let (label, at) = call.map_or((String::new(), self.clock), |c| (c.label, c.at));
            let output = output_path(&result_text(block.get("content")));
            self.start(RunKind::Shell, task, label, at, output, false);
        } else if let (Some(task), Some(c)) = (field("taskId"), call.as_ref().filter(|c| c.tool == Tool::Monitor)) {
            self.start(RunKind::Shell, task, c.label.clone(), c.at, None, false);
        } else if let (Some(agent), Some(true)) = (field("agentId"), result.and_then(|r| r.get("isAsync")).and_then(Value::as_bool)) {
            match self.running.iter_mut().find(|e| e.run.id == use_id) {
                Some(e) => {
                    e.run.id = agent.to_string();
                    e.inline = false;
                }
                // Der Aufruf lag vor dem gelesenen Stück: die Beschreibung steht im Ergebnis.
                None => self.start(RunKind::Agent, agent, label_of(result), self.clock, None, false),
            }
        } else if let (Some(task), Some(_)) = (field("task_id"), field("task_type")) {
            self.finish(task);
        } else if let Some(agent) = field("resumedAgentId").or_else(|| field("revivedAgentId")) {
            // `SendMessage` an einen fertigen Unteragenten weckt ihn wieder auf.
            let label = self.labels.get(agent).cloned().unwrap_or_default();
            self.start(RunKind::Agent, agent, label, self.clock, None, false);
        } else {
            self.finish(use_id);
        }
    }

    /// Meldungen über ein Ende. Nur Texte, die mit der Meldung beginnen: so beendet eine
    /// Eingabe, die eine Meldung bloß zitiert, nichts.
    fn notes(&mut self, s: &str) {
        if !s.trim_start().starts_with(NOTE_OPEN) {
            return;
        }
        for part in s.split(NOTE_OPEN).skip(1) {
            let body = part.split(NOTE_CLOSE).next().unwrap_or("");
            if let (Some(id), Some(_)) = (tag(body, "task-id"), tag(body, "status")) {
                self.finish(id);
            }
        }
    }

    fn live(self) -> Live {
        let oldest = self.running.iter().filter(|e| e.run.kind == RunKind::Agent).map(|e| e.seq).min();
        let agents_done = oldest.map_or(0, |o| self.agent_ends.iter().filter(|end| **end > o).count());
        let (agents, shells) = self.running.into_iter().map(|e| e.run).partition(|r| r.kind == RunKind::Agent);
        Live { shells, agents, agents_done }
    }
}

/// Zeilen eines Transcripts von alt nach neu lesen: was am Ende noch läuft. Kaputte
/// Zeilen und unbekannte Formen zählen nicht.
pub fn scan<'a>(lines: impl Iterator<Item = &'a str>) -> Live {
    let mut s = Scanner::default();
    for line in lines {
        s.line(line);
    }
    s.live()
}

/// Wörter, an denen ein Befehl als Dauerläufer gilt (Server, Tunnel, Beobachter). Bewusst
/// eng: „watch“ allein steht auch für „warte auf den Build“, und der endet. Im Zweifel
/// bleibt es beim Lauflicht.
const STEADY_WORDS: [&str; 13] = [
    "dev server",
    "dev-server",
    "devserver",
    "server starten",
    "starte server",
    "start server",
    "tunnel",
    "port forward",
    "port-forward",
    "watcher",
    "watch mode",
    "watch-modus",
    "--watch",
];

/// Läuft dieser Befehl seiner Beschreibung nach, bis man ihn beendet?
pub fn is_steady(label: &str) -> bool {
    let low = label.to_lowercase();
    STEADY_WORDS.iter().any(|w| low.contains(w)) || low.split(|c: char| !c.is_alphanumeric()).any(|w| w == "serve")
}

fn short(label: &str, english: bool) -> String {
    let label = label.trim();
    if label.is_empty() {
        return if english { "Background command" } else { "Hintergrundbefehl" }.into();
    }
    if char_len(label) <= LABEL_CHARS {
        return label.to_string();
    }
    format!("{}…", take_chars(label, LABEL_CHARS - 1).trim_end())
}

/// „3 min“, „2 Std.“, „4 Tagen“; `None` unter einer Minute.
fn span(seconds: f64, english: bool) -> Option<String> {
    let m = (seconds / 60.0).floor().max(0.0) as i64;
    let (h, d) = (m / 60, m / 1440);
    Some(match (english, m) {
        (_, 0) => return None,
        (true, _) if d >= 2 => format!("{d} d"),
        (false, _) if d >= 2 => format!("{d} Tagen"),
        (true, _) if h >= 1 => format!("{h} h"),
        (false, _) if h >= 1 => format!("{h} Std."),
        _ => format!("{m} min"),
    })
}

fn shell_value(run: &Running, now: f64, last_output: &dyn Fn(&str) -> Option<f64>, english: bool) -> String {
    match run.output.as_deref().and_then(last_output) {
        Some(at) => match (span(now - at, english), english) {
            (Some(t), true) => format!("last output {t} ago"),
            (Some(t), false) => format!("letzte Ausgabe vor {t}"),
            (None, true) => "last output just now".into(),
            (None, false) => "letzte Ausgabe gerade eben".into(),
        },
        None => match (span(now - run.started, english), english) {
            (Some(t), true) => format!("running for {t}"),
            (Some(t), false) => format!("läuft seit {t}"),
            (None, true) => "just started".into(),
            (None, false) => "gerade gestartet".into(),
        },
    }
}

/// Die Zeilen „Was läuft“: Unteragenten zuerst, dann Befehle (wartende vor Dauerläufern,
/// jüngste zuerst). `last_output` liefert die Änderungszeit einer Ausgabedatei.
pub fn bars(live: &Live, now: f64, last_output: &dyn Fn(&str) -> Option<f64>, english: bool) -> Vec<StandbyBar> {
    let mut out = Vec::new();
    if !live.agents.is_empty() {
        let (done, all) = (live.agents_done, live.agents_done + live.agents.len());
        out.push(StandbyBar {
            label: if english { "Agents" } else { "Agenten" }.into(),
            value: if english { format!("{done} of {all} done") } else { format!("{done} von {all} fertig") },
            kind: "count".into(),
            percent: (done * 100 / all) as u8,
        });
    }
    let mut shells: Vec<&Running> = live.shells.iter().collect();
    shells.sort_by(|a, b| is_steady(&a.label).cmp(&is_steady(&b.label)).then(b.started.total_cmp(&a.started)));
    for run in shells {
        let steady = is_steady(&run.label);
        out.push(StandbyBar {
            label: short(&run.label, english),
            value: match (steady, english) {
                (true, true) => "keeps running".into(),
                (true, false) => "Dauerläufer".into(),
                (false, _) => shell_value(run, now, last_output, english),
            },
            kind: if steady { "steady" } else { "wait" }.into(),
            percent: 0,
        });
    }
    if out.len() > MAX_BARS {
        let rest = out.len() - (MAX_BARS - 1);
        out.truncate(MAX_BARS - 1);
        out.push(StandbyBar {
            label: if english { format!("+{rest} more") } else { format!("+{rest} weitere") },
            value: String::new(),
            kind: "steady".into(),
            percent: 0,
        });
    }
    out
}

#[cfg(test)]
#[path = "standby_live_tests.rs"]
mod tests;
