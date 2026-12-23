//! Vom Ton zum Text (`dictation.rs`): Abschnitte von ORPHEUS erkennen lassen, auf Wunsch von
//! Claude anhand des Chats glätten.

use std::sync::mpsc::Receiver;
use std::time::Duration;

use deck_core::claude::summarize::{extract_turns, transcript_lines};
use deck_core::dictation::prompt_field::CursorContext;
use deck_core::dictation::{audio, polish};
use deck_services::connect::{Connect, ConnectError};
use deck_services::summary_run::{ClaudeCli, ClaudeRunner, WslClaude};
use serde_json::Value;
use tauri::AppHandle;

use crate::applog::note;
use crate::state::{lock, shared};

const POLISH_TIMEOUT: Duration = Duration::from_secs(25);
/// Pausen vor den weiteren Versuchen: ein gesprochener Text soll nicht an einem kurzen
/// Netzfehler verloren gehen.
const RETRY: [Duration; 2] = [Duration::from_secs(1), Duration::from_secs(3)];
/// So viel vom Ende des Transcripts reicht für die letzten Nachrichten.
const TRANSCRIPT_TAIL: u64 = 512 * 1024;

/// Abschnitte der Reihe nach erkennen; ein Diktat, eine `correlation_id`.
pub fn transcribe_all(connect: &Connect, parts: &Receiver<Vec<i16>>, language: &str) -> Result<String, ConnectError> {
    let id = deck_services::connect::dictation_id();
    let mut texts: Vec<String> = Vec::new();
    for pcm in parts {
        if !audio::has_sound(&pcm) {
            continue;
        }
        match with_retry(|| connect.transcribe(&audio::wav(&pcm), language, &id)) {
            Ok(t) => texts.push(t.trim().to_string()),
            Err(ConnectError::TooShort) => {}
            Err(e) => return Err(e),
        }
    }
    texts.retain(|t| !t.is_empty());
    Ok(texts.join(" "))
}

fn with_retry(mut send: impl FnMut() -> Result<String, ConnectError>) -> Result<String, ConnectError> {
    let mut result = send();
    for pause in RETRY {
        if !matches!(result, Err(ConnectError::Network | ConnectError::Busy | ConnectError::Server(_))) {
            break;
        }
        std::thread::sleep(pause);
        result = send();
    }
    result
}

pub fn polished(app: &AppHandle, slot: &str, text: &str, context: &CursorContext) -> Option<String> {
    let (transcript, config_dir, cwd, distro) = {
        let shared = shared(app);
        let deck = lock(&shared.deck);
        let accounts = deck.account_list();
        let account = deck.running_account(slot, &accounts);
        let transcript = deck.state_of(slot).and_then(|s| s.get("transcript")).and_then(Value::as_str).map(String::from);
        (transcript, deck.account_spec(&account, &accounts).and_then(|a| a.config_dir), deck.paths.state_dir.clone(), deck.env_of_slot(slot).wsl().map(|w| w.distro.clone()))
    };
    let turns = transcript.and_then(|p| tail(&p)).map(|t| extract_turns(&transcript_lines(&t))).unwrap_or_default();
    let prompt = polish::prompt(text, context, &turns);
    let claude: Box<dyn ClaudeRunner> = match distro {
        Some(distro) => Box::new(WslClaude { distro }),
        None => Box::new(ClaudeCli),
    };
    match claude.run_as(&prompt, polish::MODEL, POLISH_TIMEOUT, &cwd, config_dir.as_ref().map(std::path::Path::new)) {
        Ok(answer) => {
            let better = polish::accept(&answer, text);
            if better.is_none() {
                note("Diktieren: Antwort von Claude war keine Korrektur, nehme den rohen Text");
            }
            better
        }
        Err(why) => {
            note(format!("Diktieren: nicht geglättet ({why}), nehme den rohen Text"));
            None
        }
    }
}

fn tail(path: &str) -> Option<String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    f.seek(SeekFrom::Start(len.saturating_sub(TRANSCRIPT_TAIL))).ok()?;
    let mut bytes = Vec::new();
    f.read_to_end(&mut bytes).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_outage_is_bridged_but_a_refusal_is_not_repeated() {
        let mut answers = vec![Ok("Da.".to_string()), Err(ConnectError::Network)];
        assert_eq!(with_retry(|| answers.pop().unwrap()).as_deref(), Ok("Da."));
        let mut calls = 0;
        let refused = with_retry(|| {
            calls += 1;
            Err(ConnectError::Forbidden)
        });
        assert_eq!((refused, calls), (Err(ConnectError::Forbidden), 1));
    }
}
