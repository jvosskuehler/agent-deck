//! Eine Zeile eines Transcripts lesen: Kosten der Antwort und die Tickets, die sie berührt.
//!
//! Ein Ticket nennt eine Zeile über ihren Ordner (`cwd`), ihren Branch (`gitBranch`) und
//! die Pfade in ihren Werkzeugaufrufen, mit denselben Regeln wie die Karte
//! (`ref_sources::ticket_from_folder`, `ticket_from_branch`): `wt/<nr>-…`,
//! `<repo>.wt/<slug>` des Ticket-Dialogs, `ticket/<slug>`. Ohne Projektkürzel zählt eine
//! worktree-Nummer bloß (`4258`). Ein Aufruf, der mehr als drei Tickets berührt (`ls
//! wt/`), ist ein Überblick und zählt nicht. Text und Ergebnisse von Werkzeugen zählen nie.
//!
//! Inhalte der Transcripts verlassen diese Funktionen nie, nur Ticketnummern, Zeiten und
//! Zahlen; was vom Server kommt, ist schon gekürzt (`slim.rs`).

use std::collections::BTreeSet;
use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::price::{CostMix, Usage, cost, price_for};
use crate::isotime::parse_iso;
use crate::ref_sources::{ticket_from_branch, ticket_or_number_from_folder};

/// Eine Antwort des Modells mit Kosten.
#[derive(Debug, Clone, PartialEq)]
pub struct CostReply {
    pub id: String,
    pub model: String,
    pub mix: CostMix,
}

/// Was eine Transcript-Zeile hergibt.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LineFacts {
    pub at: f64,
    /// Antwort mit bekanntem Preis.
    pub reply: Option<CostReply>,
    /// Antwort mit Verbrauch, aber ohne Preis (Modellname fürs Protokoll).
    pub unpriced: Option<String>,
    /// Tickets, die diese Zeile berührt (cwd, Branch, Werkzeugaufrufe).
    pub hits: Vec<String>,
}

#[derive(Deserialize, Serialize)]
pub(super) struct Line {
    #[serde(rename = "type")]
    pub(super) kind: Option<String>,
    timestamp: Option<String>,
    cwd: Option<String>,
    #[serde(rename = "gitBranch")]
    git_branch: Option<String>,
    pub(super) message: Option<Message>,
}

#[derive(Deserialize, Serialize)]
pub(super) struct Message {
    pub(super) id: Option<String>,
    model: Option<String>,
    // `content` fehlt mit Absicht: serde überliest ihn; nur Zeilen mit möglichem Pfad
    // liest [`tool_hits`] ein zweites Mal ganz.
    usage: Option<RawUsage>,
}

#[derive(Deserialize, Serialize)]
struct RawUsage {
    input_tokens: Option<u64>,
    output_tokens: Option<u64>,
    cache_creation_input_tokens: Option<u64>,
    cache_read_input_tokens: Option<u64>,
    cache_creation: Option<CacheCreation>,
    speed: Option<String>,
}

#[derive(Deserialize, Serialize)]
struct CacheCreation {
    ephemeral_1h_input_tokens: Option<u64>,
}

/// Welches Ticket ein Ordner oder Befehl nennt. Eine Erweiterung bringt eigene Regeln mit,
/// wenn ihre worktrees anders heißen; alles Übrige (Preise, Buchen, Ansicht) bleibt dasselbe.
#[derive(Debug, Clone, Copy)]
pub struct TicketRules {
    /// Mit anderen Regeln gebuchte Kosten gelten nicht weiter (`ledger_saved.rs`).
    pub name: &'static str,
    /// Kann diese rohe Zeile einen Treffer enthalten? Billiger Vorfilter; im JSON ist `\` verdoppelt.
    pub maybe: fn(&str) -> bool,
    /// Tickets des Arbeitsordners (`cwd`), mit dem Projektkürzel.
    pub folder: fn(&str, &str) -> BTreeSet<String>,
    /// Tickets in einem Text aus einem Werkzeugaufruf, mit dem Projektkürzel.
    pub text: fn(&str, &str) -> BTreeSet<String>,
}

impl Default for TicketRules {
    fn default() -> TicketRules {
        TicketRules { name: "deck", maybe: maybe_worktree, folder: ticket_in_folder, text: tickets_in_text }
    }
}

fn ticket_in_folder(cwd: &str, prefix: &str) -> BTreeSet<String> {
    ticket_or_number_from_folder(cwd, prefix).into_iter().collect()
}

/// Höchstens so viele Tickets darf ein Werkzeugaufruf berühren, sonst ist er ein Überblick.
const OVERVIEW_TICKETS: usize = 3;

/// Ein Wort, das ein Pfad sein kann: alles bis zum nächsten Leerraum oder Shell-Zeichen.
static PATHISH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"[^\s"'`<>|&;(){}*?,]+"#).expect("PATHISH"));

/// Kann diese (noch rohe) Zeile einen worktree-Pfad enthalten? Im JSON ist `\` verdoppelt.
fn maybe_worktree(text: &str) -> bool {
    text.contains("wt/") || text.contains("wt\\") || text.contains("wt-") || text.contains("worktrees")
}

/// Die Wörter eines Textes, die ein Pfad sein können.
pub(super) fn path_words(text: &str) -> impl Iterator<Item = &str> {
    PATHISH.find_iter(text).map(|m| m.as_str()).filter(|w| w.contains(['/', '\\']))
}

/// Tickets, die ein Text (Pfad, Befehl) über worktree-Ordner berührt.
pub fn tickets_in_text(text: &str, prefix: &str) -> BTreeSet<String> {
    if !maybe_worktree(text) {
        return BTreeSet::new();
    }
    path_words(text).filter(|w| maybe_worktree(w)).filter_map(|w| ticket_or_number_from_folder(w, prefix)).collect()
}

fn strings<'a>(v: &'a Value, out: &mut Vec<&'a str>) {
    match v {
        Value::String(s) => out.push(s),
        Value::Array(a) => a.iter().for_each(|x| strings(x, out)),
        Value::Object(o) => o.values().for_each(|x| strings(x, out)),
        _ => {}
    }
}

/// Je Werkzeugaufruf einer Antwortzeile die Texte seiner Eingabe.
pub(super) fn tool_texts(line: &Value) -> Vec<Vec<&str>> {
    let blocks = line.pointer("/message/content").and_then(Value::as_array).into_iter().flatten();
    blocks
        .filter(|b| b.get("type").and_then(Value::as_str) == Some("tool_use"))
        .map(|b| {
            let mut texts = Vec::new();
            if let Some(input) = b.get("input") {
                strings(input, &mut texts);
            }
            texts
        })
        .collect()
}

/// Tickets aus den Werkzeugaufrufen einer Antwortzeile (nur Eingaben der Aufrufe).
fn tool_hits(line: &str, prefix: &str, rules: &TicketRules) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let Ok(v) = serde_json::from_str::<Value>(line) else { return out };
    for texts in tool_texts(&v) {
        let call: BTreeSet<String> = texts.iter().flat_map(|t| (rules.text)(t, prefix)).collect();
        if call.len() <= OVERVIEW_TICKETS {
            out.extend(call);
        }
    }
    out
}

/// Eine Transcript-Zeile lesen; `None` = nichts Brauchbares (ohne Antwort und ohne Pfad,
/// kaputtes JSON, ohne Zeit).
pub fn read_line(line: &str, prefix: &str, rules: &TicketRules) -> Option<LineFacts> {
    // Vorfilter: die allermeisten Zeilen sind Ergebnisse und Text ohne beides; die werden
    // gar nicht erst zerlegt. Den Branch tragen die Zeilen, die ohnehin zerlegt werden.
    let maybe_path = (rules.maybe)(line);
    if !maybe_path && !line.contains("\"usage\"") {
        return None;
    }
    let l: Line = serde_json::from_str(line).ok()?;
    let at = parse_iso(l.timestamp.as_deref()?)?;
    let mut hits = l.cwd.as_deref().map(|cwd| (rules.folder)(cwd, prefix)).unwrap_or_default();
    if let Some(t) = l.git_branch.as_deref().and_then(|b| ticket_from_branch(b, prefix)) {
        hits.insert(t);
    }
    let assistant = l.kind.as_deref() == Some("assistant");
    if assistant && maybe_path {
        hits.extend(tool_hits(line, prefix, rules));
    }
    let mut facts = LineFacts { at, hits: hits.into_iter().collect(), ..LineFacts::default() };
    let Some(m) = l.message.filter(|_| assistant) else { return Some(facts) };
    let model = m.model.unwrap_or_default();
    if let (Some(u), Some(id)) = (m.usage, m.id.filter(|s| !s.is_empty()))
        && model != "<synthetic>"
    {
        let write = u.cache_creation_input_tokens.unwrap_or(0);
        let write_1h = u.cache_creation.and_then(|c| c.ephemeral_1h_input_tokens).unwrap_or(0).min(write);
        let usage = Usage {
            input: u.input_tokens.unwrap_or(0),
            output: u.output_tokens.unwrap_or(0),
            write_5m: write - write_1h,
            write_1h,
            read: u.cache_read_input_tokens.unwrap_or(0),
        };
        let prompt = usage.input + write + usage.read;
        match price_for(&model, prompt, u.speed.as_deref()) {
            Some(price) => facts.reply = Some(CostReply { id, model, mix: cost(&usage, &price) }),
            None => facts.unpriced = Some(model),
        }
    }
    Some(facts)
}

#[cfg(test)]
#[path = "line_tests.rs"]
pub(crate) mod tests;
