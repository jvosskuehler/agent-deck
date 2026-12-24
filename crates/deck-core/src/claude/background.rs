//! Chats, die Claude Code in den Hintergrund gelegt hat (`/bg`, `claude --bg`).
//!
//! Sie laufen im Hintergrunddienst des Kontos weiter, unter dem sie dorthin kamen, auch
//! wenn ihr Fenster endet. `claude --resume` lehnt eine solche Session ab, solange sie
//! läuft („That session is running in the background“, Claude Code 2.1.357). Vor einem
//! Neustart beendet das Deck sie darum mit `claude stop <job>`; der Verlauf bleibt.

use serde_json::Value;

use crate::field::text;

/// Eine laufende Hintergrundsitzung aus `sessions\<pid>.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Background {
    pub session_id: String,
    /// Kennung für `claude stop`, zugleich der Ordner unter `jobs\`.
    pub job: String,
    pub pid: u32,
    /// Startzeit des Prozesses (FILETIME): eine wiederverwendete PID zählt nicht.
    pub started: Option<u64>,
}

/// `None` = kein Hintergrund-Chat oder nicht lesbar.
pub fn parse(file: &[u8]) -> Option<Background> {
    let v: Value = serde_json::from_slice(file).ok()?;
    if text(v.get("kind")) != Some("bg") {
        return None;
    }
    let job = text(v.get("jobId")).filter(|j| !j.starts_with('-') && j.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))?;
    Some(Background {
        session_id: text(v.get("sessionId"))?.to_string(),
        job: job.to_string(),
        pid: u32::try_from(v.get("pid")?.as_u64()?).ok()?,
        started: text(v.get("procStart")).and_then(|s| s.parse().ok()),
    })
}

/// Der Kontoordner, in dessen Dienst der Job läuft (`jobs\<job>\state.json`); `None` = das
/// Hauptkonto. Nur dieser Dienst kann ihn beenden.
pub fn config_dir(state: &[u8]) -> Option<String> {
    let v: Value = serde_json::from_slice(state).ok()?;
    text(v.get("providerEnv")?.get("CLAUDE_CONFIG_DIR")).filter(|d| !d.is_empty()).map(String::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_background_chat_with_a_plain_job_id_counts() {
        let bg = br#"{"pid":35812,"sessionId":"907bf407-3f33","kind":"bg","jobId":"907bf407","procStart":"134425310642768180"}"#;
        assert_eq!(parse(bg), Some(Background { session_id: "907bf407-3f33".into(), job: "907bf407".into(), pid: 35812, started: Some(134_425_310_642_768_180) }));
        assert_eq!(parse(br#"{"pid":1,"sessionId":"s","kind":"interactive"}"#), None);
        assert_eq!(parse(br#"{"pid":1,"sessionId":"s","kind":"bg","jobId":"--all"}"#), None, "sähe für claude wie ein Schalter aus");
        assert_eq!(parse(br#"{"pid":1,"sessionId":"s","kind":"bg","jobId":"..\\x"}"#), None);
        assert_eq!(parse(b"{"), None);
    }

    #[test]
    fn the_job_names_the_account_folder_it_runs_under() {
        assert_eq!(config_dir(br#"{"providerEnv":{"CLAUDE_CONFIG_DIR":"C:\\x\\accounts\\a2"}}"#).as_deref(), Some(r"C:\x\accounts\a2"));
        assert_eq!(config_dir(br#"{"providerEnv":{}}"#), None);
        assert_eq!(config_dir(b"{}"), None);
    }
}
