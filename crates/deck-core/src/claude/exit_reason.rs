//! Wie und warum claude endete. Aus seiner Fehlerausgabe wird ein fester Begriff; der Text
//! selbst kommt in kein Protokoll, er kann aus dem Verlauf stammen. Im Agentenfenster gehört
//! die Ausgabe dem Terminal, dort legt `wt_agent.ps1` nur Exit-Code und Dauer ab.

use std::path::{Path, PathBuf};

use crate::field::number;
use crate::paths::load_json;

/// `state\<slot>.exit`: `{"code": 1, "seconds": 1.4}`, solange die Shell nach claude weiterlebt.
pub fn exit_path(state_dir: &Path, slot: &str) -> PathBuf {
    state_dir.join(format!("{slot}.exit"))
}

/// Das letzte Ende von claude in diesem Fenster, fürs Protokoll.
pub fn exit_text(state_dir: &Path, slot: &str) -> String {
    let v = load_json(&exit_path(state_dir, slot));
    let field = |k: &str| number(v.as_ref()?.get(k));
    match (field("code"), field("seconds")) {
        (Some(code), Some(s)) => format!("Exit-Code {code:.0} nach {s:.1} s"),
        _ => "Exit-Code unbekannt".into(),
    }
}

const KNOWN: &[(&str, &[&str])] = &[
    ("session_not_found", &["no conversation found", "session not found"]),
    ("session_in_use", &["already in use", "already running", "running in the background"]),
    ("not_signed_in", &["not logged in", "/login", "invalid api key", "oauth token", "authentication_error"]),
    ("limit", &["usage limit", "weekly limit", "rate_limit"]),
    ("network", &["enotfound", "econnrefused", "econnreset", "etimedout", "fetch failed", "unable to connect"]),
    ("out_of_memory", &["out of memory"]),
    ("bad_arguments", &["unknown option", "invalid value", "error: option"]),
];

/// `None` = claude schrieb nichts; `other` = etwas, das hier keinen Begriff hat.
pub fn exit_reason(stderr: &str) -> Option<&'static str> {
    let text = stderr.trim().to_lowercase();
    if text.is_empty() {
        return None;
    }
    Some(KNOWN.iter().find(|(_, signs)| signs.iter().any(|s| text.contains(s))).map_or("other", |(name, _)| name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_end_in_a_window_names_code_and_duration_and_garbage_reads_as_unknown() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(exit_text(d.path(), "B1"), "Exit-Code unbekannt");
        std::fs::write(exit_path(d.path(), "B1"), r#"{"code":1,"seconds":1.44}"#).unwrap();
        assert_eq!(exit_text(d.path(), "B1"), "Exit-Code 1 nach 1.4 s");
        std::fs::write(exit_path(d.path(), "B1"), r#"{"code":"x"}"#).unwrap();
        assert_eq!(exit_text(d.path(), "B1"), "Exit-Code unbekannt");
    }

    #[test]
    fn the_reason_is_a_fixed_word_and_never_the_text() {
        let cases = [
            ("", None),
            (" \n", None),
            ("No conversation found with session ID: 1234", Some("session_not_found")),
            ("Error: Session 12 is already running", Some("session_in_use")),
            ("Not logged in. Please run /login", Some("not_signed_in")),
            ("error: unknown option '--x'", Some("bad_arguments")),
            ("Befund von Frau Beispiel", Some("other")),
        ];
        for (text, want) in cases {
            assert_eq!(exit_reason(text), want, "{text}");
        }
    }
}
