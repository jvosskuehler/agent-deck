//! Was das Startskript im Fenster eines Agenten wissen muss, als Base64-JSON auf der
//! Kommandozeile (`wt_agent.ps1 -Spec …`), und das Konto, unter dem er startet.
//!
//! Base64, weil die Zeile durch zwei Parser muss (wt.exe, dann PowerShell) und weder `;`
//! noch Anführungszeichen beide unbeschadet überstehen. Umgebungsvariablen an `wt.exe`
//! erreichen das neue Fenster nicht, darum reist auch Claudes Konfigurationsordner
//! (`CLAUDE_CONFIG_DIR`) in der Spec und wird vom Skript gesetzt.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn b64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(B64[((n >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn b64_decode(s: &str) -> Option<Vec<u8>> {
    let vals: Vec<u32> = s
        .bytes()
        .filter(|b| *b != b'=')
        .map(|b| B64.iter().position(|x| *x == b).map(|p| p as u32))
        .collect::<Option<_>>()?;
    let mut out = Vec::new();
    for chunk in vals.chunks(4) {
        let n = chunk.iter().enumerate().fold(0u32, |acc, (i, v)| acc | (v << (18 - 6 * i)));
        for i in 0..chunk.len().saturating_sub(1) {
            out.push((n >> (16 - 8 * i)) as u8);
        }
    }
    Some(out)
}

/// Das Konto, unter dem ein Agent startet (`deck_core::accounts`). Ohne Angabe (`None` an
/// den Aufrufstellen) startet er wie eh und je unter dem Hauptkonto.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchAccount {
    /// Konto-Id (`main`, `a2` …).
    pub id: String,
    /// Claudes Konfigurationsordner dieses Kontos; `None` beim Hauptkonto: dann setzt das
    /// Skript nichts, und es gilt, was der Rechner vorgibt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config_dir: Option<String>,
    /// Name des Kontos für die Statuszeile (`AGENT_DECK_ACCOUNT`); nur gesetzt, wenn es
    /// mehr als ein Konto gibt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// Slot, State-Ordner und claude-Argumente für das Startskript (Hauptkonto).
pub fn launch_spec(slot: &str, state_dir: &str, argv: &[String]) -> String {
    launch_spec_for(slot, state_dir, argv, None)
}

/// Wie [`launch_spec`], dazu das Konto: `account_id`, `config_dir` und `account` stehen nur
/// in der Spec, wenn sie etwas zu setzen haben.
pub fn launch_spec_for(slot: &str, state_dir: &str, argv: &[String], account: Option<&LaunchAccount>) -> String {
    let mut spec = json!({"slot": slot, "state": state_dir, "args": argv});
    if let Some(id) = account.map(|a| a.id.as_str()).filter(|id| !id.is_empty()) {
        spec["account_id"] = id.into();
    }
    if let Some(dir) = account.and_then(|a| a.config_dir.as_deref()).filter(|d| !d.is_empty()) {
        spec["config_dir"] = dir.into();
    }
    if let Some(label) = account.and_then(|a| a.label.as_deref()).filter(|l| !l.is_empty()) {
        spec["account"] = label.into();
    }
    encode_spec(&spec)
}

/// Spec für das Anmeldefenster eines Kontos (`wt_login.ps1`): der Ordner, in dem
/// `claude auth login` die Anmeldung ablegt (`None` = Hauptkonto), und der Name fürs Auge.
pub fn login_spec(config_dir: Option<&str>, label: &str, english: bool) -> String {
    let mut spec = json!({"account": label, "lang": if english { "en" } else { "de" }});
    if let Some(dir) = config_dir.filter(|d| !d.is_empty()) {
        spec["config_dir"] = dir.into();
    }
    encode_spec(&spec)
}

/// Fenstertitel des Anmeldefensters eines Kontos: daran findet das Deck es wieder.
pub fn login_title(id: &str) -> String {
    format!("Claude {id}")
}

/// Kommandozeile für das Anmeldefenster: ein eigenes, sichtbares Fenster von Windows
/// Terminal (`-w new`), darin PowerShell mit `wt_login.ps1`. Der Titel trägt nur die
/// Konto-Id: ein frei gewählter Name könnte ein `;` enthalten, das wt.exe als Trenner läse.
pub fn login_argv(wt_exe: &str, shell: &str, script: &str, spec: &str, id: &str, cwd: &str) -> Vec<String> {
    let title = login_title(id);
    [wt_exe, "-w", "new", "new-tab", "--title", &title, "--suppressApplicationTitle", "-d", cwd, shell, "-NoLogo", "-NoExit", "-ExecutionPolicy", "Bypass", "-File", script, "-Spec", spec]
        .iter()
        .map(|s| s.to_string())
        .collect()
}

/// JSON als Base64 für eine Kommandozeile durch wt.exe (auch `wsl_launch::WslSpec`).
pub fn encode_spec(v: &Value) -> String {
    b64_encode(v.to_string().as_bytes())
}

/// Umkehrung von `launch_spec` (Tests und Diagnose).
pub fn decode_spec(spec: &str) -> Option<Value> {
    let bytes = b64_decode(spec)?;
    serde_json::from_slice(&bytes).ok()
}
