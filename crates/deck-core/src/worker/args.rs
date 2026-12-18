//! Befehlszeile von `deck-worker` und die Argumente, mit denen der Aufseher claude startet.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::json;

/// Variablen, die ein Arbeiter nicht erbt: die einer aufrufenden Claude-Sitzung (sonst
/// speichert claude kein Transcript), die Kachel-Kennung des Decks (Vertrag 4: ein
/// Arbeiter ist keine Kachel) und die Herkunftsmarke (sonst räumt das Deck den Arbeiter
/// als Rest eines geschlossenen Chats ab).
pub const CLEARED_ENV: &[&str] = &[
    "CLAUDECODE",
    "CLAUDE_CODE_CHILD_SESSION",
    "CLAUDE_CODE_SESSION_ID",
    "CLAUDE_CODE_SESSION_ATTENDED",
    "CLAUDE_CODE_ENTRYPOINT",
    "CLAUDE_CODE_EXECPATH",
    "CLAUDE_CODE_MESSAGING_SOCKET",
    "CLAUDE_CODE_MESSAGING_TOKEN",
    "CLAUDE_CONFIG_DIR",
    "NO_COLOR",
    "AGENT_SLOT",
    "AGENT_DECK_SHELL",
    "AGENT_DECK_ACCOUNT",
    "AGENT_DECK_ACCOUNT_ID",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PromptSource {
    File(PathBuf),
    Text(String),
}

/// Was `start` festlegt; liegt für den Aufseher als `workers\<name>.spec.json` bereit.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Spec {
    pub name: String,
    pub cwd: String,
    pub prompt: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub permission_mode: Option<String>,
    pub account: Option<String>,
    /// Weitere claude-Argumente nach `--`; stehen zuletzt, weil manche Schalter
    /// (`--allowedTools`) alle folgenden Wörter schlucken.
    pub extra: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Start { spec: Spec, prompt: PromptSource },
    Wait { name: String, timeout: Option<f64> },
    Status { name: String, json: bool },
    List { json: bool },
    Stop { name: String },
    Switch { name: String, to: Option<String> },
    Send { name: String, prompt: PromptSource },
    /// Intern: der losgelöste Aufseher.
    Supervise { name: String },
}

pub const USAGE: &str = "deck-worker start <name> --cwd <ordner> (--prompt-file <datei> | --prompt <text>) [--model <m>] [--effort <e>] \
[--permission-mode <m>] [--account <id>] [-- <claude-Argumente>]
deck-worker wait <name> [--timeout <s>]
deck-worker status <name> [--json]
deck-worker list [--json]
deck-worker stop <name>
deck-worker switch <name> [--to <konto-id>]
deck-worker send <name> (--prompt-file <datei> | --prompt <text>)";

/// Name eines Arbeiters: geht in Datei- und Ordnernamen.
pub fn valid_name(name: &str) -> bool {
    (1..=40).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

pub fn parse(args: &[String]) -> Result<Command, String> {
    let (verb, rest) = args.split_first().ok_or("Befehl fehlt")?;
    let (own, extra) = match rest.iter().position(|a| a == "--") {
        Some(i) => (&rest[..i], rest[i + 1..].to_vec()),
        None => (rest, Vec::new()),
    };
    let mut name = None;
    let mut opts: Vec<(&str, Option<&str>)> = Vec::new();
    let mut it = own.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--json" => opts.push(("--json", None)),
            flag if flag.starts_with("--") => opts.push((flag, Some(it.next().ok_or(format!("{flag} braucht einen Wert"))?.as_str()))),
            _ if name.is_none() => name = Some(a.clone()),
            other => return Err(format!("Unerwartet: {other}")),
        }
    }
    let get = |key: &str| opts.iter().find(|(k, _)| *k == key).and_then(|(_, v)| v.map(String::from));
    let json = opts.iter().any(|(k, _)| *k == "--json");
    if let Some((bad, _)) = opts.iter().find(|(k, _)| !allowed(verb, k)) {
        return Err(format!("{bad} passt nicht zu {verb}"));
    }
    let named = || name.clone().filter(|n| valid_name(n)).ok_or("Name fehlt oder ungültig (a-z, 0-9, - und _, höchstens 40)".to_string());
    let prompt = || match (get("--prompt-file"), get("--prompt")) {
        (Some(f), None) => Ok(PromptSource::File(f.into())),
        (None, Some(t)) => Ok(PromptSource::Text(t)),
        _ => Err("genau eins von --prompt-file und --prompt".to_string()),
    };
    if !extra.is_empty() && verb != "start" {
        return Err("Argumente nach -- gibt es nur bei start".into());
    }
    Ok(match verb.as_str() {
        "start" => Command::Start {
            spec: Spec {
                name: named()?,
                cwd: get("--cwd").ok_or("--cwd fehlt")?,
                model: get("--model"),
                effort: get("--effort"),
                permission_mode: get("--permission-mode"),
                account: get("--account"),
                extra,
                ..Spec::default()
            },
            prompt: prompt()?,
        },
        "wait" => Command::Wait {
            name: named()?,
            timeout: get("--timeout").map(|t| t.parse::<f64>().map_err(|_| "--timeout in Sekunden")).transpose()?,
        },
        "status" => Command::Status { name: named()?, json },
        "list" => Command::List { json },
        "stop" => Command::Stop { name: named()? },
        "switch" => Command::Switch { name: named()?, to: get("--to") },
        "send" => Command::Send { name: named()?, prompt: prompt()? },
        "supervise" => Command::Supervise { name: named()? },
        other => return Err(format!("Unbekannter Befehl: {other}")),
    })
}

fn allowed(verb: &str, key: &str) -> bool {
    let keys: &[&str] = match verb {
        "start" => &["--cwd", "--prompt-file", "--prompt", "--model", "--effort", "--permission-mode", "--account"],
        "wait" => &["--timeout"],
        "status" | "list" => &["--json"],
        "switch" => &["--to"],
        "send" => &["--prompt-file", "--prompt"],
        _ => &[],
    };
    keys.contains(&key)
}

/// Die claude-Argumente eines Arbeiters; `resume` setzt eine Sitzung fort.
pub fn claude_args(spec: &Spec, resume: Option<&str>) -> Vec<String> {
    let mut out: Vec<String> =
        ["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--allow-account-switch"].map(String::from).to_vec();
    for (flag, value) in [("--model", &spec.model), ("--effort", &spec.effort), ("--permission-mode", &spec.permission_mode)] {
        if let Some(v) = value {
            out.extend([flag.to_string(), v.clone()]);
        }
    }
    if let Some(id) = resume {
        out.extend(["--resume".to_string(), id.to_string()]);
    }
    out.extend(spec.extra.iter().cloned());
    out
}

/// Eine Nachricht als stream-json-Zeile für claudes stdin.
pub fn user_line(text: &str) -> String {
    json!({"type": "user", "message": {"role": "user", "content": text}}).to_string()
}
