//! Die Flag-Zeile für `claude` beim Start eines Agenten (`--model`, `--effort`,
//! `--permission-mode`, auf Wunsch `--resume`).
//!
//! Die Zeile geht als Text in eine Shell (Startskript der Terminal-Agenten). Darum kommt nur hinein, was die Prüfungen hier
//! besteht; alles andere fällt still weg.

use std::sync::LazyLock;

use regex::Regex;


/// Eine Session-ID ist eine UUID. Keine Kosmetik: der Wert landet ungeschützt in einer
/// Shell-Zeile (`claude --resume "<id>"`), und eine Datei ist kein Beweis.
static UUID: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}$").expect("UUID")
});
/// Modellnamen wie `opus[1m]`.
static MODEL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z0-9._\-\[\]]+$").expect("MODEL"));

/// Gültige `--effort`-Level; `ultracode` ist keins, sondern xhigh plus ein Schalter,
/// den die CLI nicht kennt.
const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

/// Deck-Modusname → `--permission-mode`. Bewusst nur die vier, die das Deck selbst
/// setzt: Berechtigungen per Automatik AUFZUWEITEN (bypass) wäre der falsche Fehler.
fn cli_mode(mode: &str) -> Option<&'static str> {
    match mode {
        "manual" => Some("default"),
        "accept" => Some("acceptEdits"),
        "plan" => Some("plan"),
        "auto" => Some("auto"),
        _ => None,
    }
}

/// Das Modell zum Fortsetzen: das laufende, außer es ist dieselbe Familie wie die Vorgabe
/// neuer Agenten. Dann die Vorgabe, denn die statusLine nennt `opus[1m]` nur `claude-opus-5-5`
/// und ein Start damit verlöre das große Kontextfenster.
pub fn resume_model(running: Option<&str>, default: Option<&str>) -> Option<String> {
    let base = |m: &str| m.split('[').next().unwrap_or(m).trim().to_lowercase();
    let family = |m: &str| {
        let b = base(m);
        ["fable", "opus", "sonnet", "haiku"].into_iter().find(|f| b == *f || b.contains(&format!("-{f}"))).map(String::from).unwrap_or(b)
    };
    match (running.map(str::trim).filter(|m| !m.is_empty()), default) {
        (Some(r), Some(d)) if family(r) == family(d) => Some(d.to_string()),
        (Some(r), _) => Some(r.to_string()),
        (None, d) => d.map(String::from),
    }
}

/// Ein Modellname, der auf eine Befehlszeile darf.
pub fn valid_model(m: &str) -> Option<&str> {
    Some(m.trim()).filter(|m| MODEL.is_match(m) && !m.starts_with('-'))
}

pub fn valid_effort(e: &str) -> Option<&str> {
    Some(e.trim()).filter(|e| EFFORTS.contains(e))
}

/// Ist das eine brauchbare Session-ID (UUID, Rand-Leerraum egal)?
pub fn valid_session(sid: &str) -> bool {
    UUID.is_match(sid.trim())
}

/// Die Flag-Zeile für `claude`, fertig zitiert, in fester Reihenfolge. Was die Prüfungen
/// nicht besteht, fällt still weg: ein Agent ohne sein Modell ist ärgerlich, eine
/// Zeichenkette, die eine Shell-Zeile aufbricht, ist ein Loch.
pub fn flags(session_id: Option<&str>, model: Option<&str>, effort: Option<&str>, mode: Option<&str>) -> String {
    let mut parts = Vec::new();
    if let Some(sid) = session_id.filter(|s| valid_session(s)) {
        parts.push(format!("--resume \"{}\"", sid.trim()));
    }
    if let Some(m) = model.map(str::trim).filter(|m| MODEL.is_match(m)) {
        parts.push(format!("--model \"{m}\""));
    }
    if let Some(e) = effort {
        let lvl = e.trim().to_lowercase();
        let lvl = if lvl == "ultracode" { "xhigh".to_string() } else { lvl };
        if EFFORTS.contains(&lvl.as_str()) {
            parts.push(format!("--effort {lvl}"));
        }
    }
    if let Some(cli) = mode.and_then(|m| cli_mode(&m.trim().to_lowercase())) {
        parts.push(format!("--permission-mode {cli}"));
    }
    parts.join(" ")
}
