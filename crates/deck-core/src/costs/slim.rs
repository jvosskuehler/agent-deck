//! Eine Transcript-Zeile auf das gekürzt, was die Kostenrechnung daraus liest: Verbrauch,
//! Ordner, Branch und die Pfade in den Werkzeugaufrufen. So schickt sie der Server; gebucht
//! wird auf dem Laptop, mit dessen Preisen und Ticket-Regeln.

use std::collections::BTreeSet;

use serde_json::{Value, json};

use super::line::{Line, path_words, tool_texts};

/// Längere „Pfade“ sind keine (Daten in einem Befehl).
const PATH_MAX: usize = 300;

/// `None`: für die Kosten steht nichts Neues darin. `last` = Antwort der Zeile davor in
/// derselben Datei; Claude Code schreibt je Baustein einer Antwort eine Zeile mit demselben Verbrauch.
pub fn slim(line: &str, last: &mut String) -> Option<String> {
    if !line.contains("\"usage\"") {
        return None;
    }
    let l: Line = serde_json::from_str(line).ok()?;
    if l.kind.as_deref() != Some("assistant") {
        return None;
    }
    let id = l.message.as_ref()?.id.clone().unwrap_or_default();
    let full: Value = serde_json::from_str(line).ok()?;
    let paths = |texts: Vec<&str>| -> BTreeSet<String> { texts.into_iter().flat_map(path_words).filter(|w| w.len() <= PATH_MAX).map(String::from).collect() };
    let calls: Vec<Value> =
        tool_texts(&full).into_iter().map(paths).filter(|p| !p.is_empty()).map(|p| json!({"type": "tool_use", "input": p})).collect();
    let again = std::mem::replace(last, id) == *last;
    if again && calls.is_empty() {
        return None;
    }
    let mut out = serde_json::to_value(&l).ok()?;
    out["message"]["content"] = calls.into();
    Some(out.to_string())
}

#[cfg(test)]
mod tests {
    use super::super::line::tests::reply;
    use super::super::line::{TicketRules, read_line};
    use super::*;

    const TS: &str = "2026-11-16T08:00:00Z";

    #[test]
    fn a_shortened_line_books_exactly_like_the_whole_one() {
        let whole = reply("m", TS, "claude-opus-5-5", r#"{"command":"cd /home/j/wt/4258-api && echo 'geheimer Text'","n":[1]}"#);
        let short = slim(&whole, &mut String::new()).unwrap();
        let read = |l: &str| read_line(l, "DEMO", &TicketRules::default()).unwrap();
        assert_eq!(read(&short), read(&whole));
        assert_eq!(read(&short).hits, ["DEMO-4258"]);
        assert!(!short.contains("geheimer") && !short.contains('\n'), "{short}");
    }

    #[test]
    fn an_overview_call_stays_one_call() {
        let whole = reply("m", TS, "claude-opus-5-5", r#"{"command":"ls wt/1001-a wt/1002-a wt/1003-a wt/1004-a"}"#);
        let short = slim(&whole, &mut String::new()).unwrap();
        assert!(read_line(&short, "DEMO", &TicketRules::default()).unwrap().hits.is_empty());
    }

    #[test]
    fn further_lines_of_an_answer_count_only_with_a_path() {
        let mut last = String::new();
        let (text, call) = (reply("a", TS, "claude-opus-5-5", ""), reply("a", TS, "claude-opus-5-5", r#"{"file_path":"/r/wt/7-x/y"}"#));
        assert!(slim(&text, &mut last).is_some());
        assert_eq!(slim(&text, &mut last), None);
        assert!(slim(&call, &mut last).is_some());
        assert!(slim(&reply("b", TS, "claude-opus-5-5", ""), &mut last).is_some());
        for noise in [r#"{"type":"user","message":{"content":"\"usage\""}}"#, r#"{"type":"assistant","usage" halb"#, ""] {
            assert_eq!(slim(noise, &mut last), None);
        }
    }
}
