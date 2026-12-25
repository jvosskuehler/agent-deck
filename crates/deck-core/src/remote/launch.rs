//! Der Start eines Agenten auf dem Server.
//!
//! `deck-remote.exe <WindowSpec>` steht im Fenster und ruft per ssh
//! `deck-server attach <ServerSpec>` auf; der Server legt die `tmux`-Sitzung an oder
//! hängt sich an die laufende. Beide Angaben reisen als Base64-JSON, so kommt nichts
//! davon mit einer Shell in Berührung.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::accounts::ServerAccount;
use super::host::Host;
use crate::claude::hook_setup::{HOOKS, STATUSLINE_REFRESH_S, TAIL};
use crate::claude::settings::ClaudeValues;

/// Ordner des Decks auf dem Server, unter `$HOME`.
pub const BASE: &str = ".local/share/agent-deck";
pub const SERVER_EXE: &str = "deck-server";

/// Antworten von `deck-server attach`, die das Fenster unterscheidet.
pub const EXIT_LOST: i32 = 75;
/// `deck-server git`: in dem worktree arbeitet noch jemand.
pub const EXIT_BUSY: i32 = 76;
/// ssh selbst scheiterte (keine Verbindung).
pub const EXIT_SSH: i32 = 255;
/// Das Programm fehlt auf dem Server (wird gerade kopiert).
pub const EXIT_MISSING: i32 = 127;

/// Der Exit-Code von ssh. Bricht der Server die Verbindung hart ab (Neustart), meldet das ssh
/// von Windows -1 statt 255.
pub fn ssh_exit(code: Option<i32>) -> i32 {
    match code {
        Some(-1) => EXIT_SSH,
        Some(c) => c,
        None => 1,
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ServerSpec {
    pub name: String,
    pub slot: String,
    /// Arbeitsordner (Linux-Pfad).
    pub cwd: String,
    /// Argumente für `claude`.
    pub args: Vec<String>,
    /// Einstellungen des Laptops, die auch dort gelten sollen ([`carried_settings`]).
    pub settings: Map<String, Value>,
    /// Name in der Liste auf claude.ai und in der App; leer = ohne Remote Control.
    #[serde(default)]
    pub remote_control: String,
    /// Die Fortschrittsregel mitgeben (`paths::STANDBY_RULE_FILE`).
    #[serde(default)]
    pub rule: bool,
    #[serde(default)]
    pub english: bool,
    /// Unter welchem Konto; `None` = Sitzung aus einer älteren Fassung, läuft unter `~/.claude`.
    #[serde(default)]
    pub account: Option<ServerAccount>,
    /// Neustart derselben Sitzung (Kontowechsel): ist die Zahl größer als die der laufenden,
    /// beendet der Server sie und startet sie nach diesen Angaben. So läuft ein Agent nie
    /// doppelt, und ein wiederholter Versuch (Netz weg) startet kein zweites Mal.
    #[serde(default)]
    pub renew: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WindowSpec {
    pub slot: String,
    /// Zustandsordner des Decks (Windows-Pfad), für die Marke `.wtpid`.
    pub state: String,
    pub host: String,
    /// Fassung der Programme auf dem Server ([`server_program`]).
    pub stamp: String,
    pub server: ServerSpec,
}

/// Ein git-Aufruf auf dem Server (`deck-server git`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GitCall {
    pub dir: String,
    pub args: Vec<String>,
}

pub fn encode<T: Serialize>(v: &T) -> String {
    crate::wt::encode_spec(&serde_json::to_value(v).unwrap_or(Value::Null))
}

pub fn decode<T: for<'a> Deserialize<'a>>(raw: &str) -> Option<T> {
    serde_json::from_value(crate::wt::decode_spec(raw)?).ok()
}

/// Ordner einer Fassung der Server-Programme. Je Fassung einer: ein Update tauscht nie ein
/// Programm unter einem laufenden Agenten, und zwei Decks verschiedener Stände vertragen sich.
pub fn bin_dir(stamp: &str) -> String {
    format!("{BASE}/bin/{stamp}")
}

pub fn valid_stamp(stamp: &str) -> bool {
    !stamp.is_empty() && stamp.len() <= 40 && stamp.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// Aufruf eines Server-Programms, wie ihn jede Login-Shell versteht (auch fish, csh).
pub fn server_program(stamp: &str) -> String {
    format!("~/{}/{SERVER_EXE}", bin_dir(stamp))
}

impl WindowSpec {
    /// Das ganze ssh-Kommando des Fensters.
    pub fn ssh_argv(&self) -> Option<Vec<String>> {
        if !valid_stamp(&self.stamp) {
            return None;
        }
        let mut v = Host::parse(&self.host).ok()?.ssh_args(true, false);
        v.push(format!("{} attach {}", server_program(&self.stamp), encode(&self.server)));
        Some(v)
    }
}

/// Modus, Effort und Sprache des Laptops: `claude` liest auf dem Server dessen eigene
/// Einstellungen, neue Agenten sollen aber starten wie zu Hause.
pub fn carried_settings(v: &ClaudeValues) -> Map<String, Value> {
    let mut m = Map::new();
    if let Some(mode) = &v.mode {
        m.insert("permissions".into(), json!({"defaultMode": mode}));
    }
    if let Some(e) = &v.effort {
        m.insert("effortLevel".into(), e.clone());
    }
    if v.ultracode {
        m.insert("ultracode".into(), true.into());
    }
    if let Some(l) = &v.language {
        m.insert("language".into(), l.clone());
    }
    m
}

/// Die Einstellungen, die der Agent per `--settings` bekommt: Aussehen (`look`), Vorgaben
/// des Laptops, dazu Hooks und Infozeile aus `bin`. Claudes eigene Datei auf dem Server
/// bleibt unberührt, wer dort ohne Deck arbeitet, merkt nichts.
pub fn session_settings(look: Map<String, Value>, carried: &Map<String, Value>, bin: &str) -> Map<String, Value> {
    let mut out = look;
    out.extend(carried.clone());
    let mut hooks = Map::new();
    for (event, status, matcher) in HOOKS {
        let mut group = Map::new();
        if let Some(m) = matcher {
            group.insert("matcher".into(), m.into());
        }
        group.insert("hooks".into(), json!([{"type": "command", "command": format!("\"{bin}/deck-report\" {status} {TAIL}")}]));
        hooks.insert(event.into(), json!([group]));
    }
    out.insert("hooks".into(), hooks.into());
    out.insert("statusLine".into(), json!({"type": "command", "command": format!("\"{bin}/deck-statusline\" {TAIL}"), "refreshInterval": STATUSLINE_REFRESH_S}));
    out
}

/// Argumente, um eine Session nach einem Neustart des Servers fortzusetzen: ohne den
/// ersten Prompt (der liefe sonst noch einmal), mit `--resume` auf ihre letzte Id.
pub fn resume_args(args: &[String], session_id: &str) -> Vec<String> {
    let mut out: Vec<String> = vec!["--resume".into(), session_id.into()];
    let mut it = args.iter().peekable();
    while let Some(a) = it.next() {
        if !a.starts_with('-') {
            continue;
        }
        let value = it.next_if(|n| !n.starts_with('-')).cloned();
        if a == "--resume" || a == "-r" || a == "--continue" || a == "-c" {
            continue;
        }
        out.push(a.clone());
        out.extend(value);
    }
    out
}

/// Pause vor dem nächsten Verbindungsversuch (s).
pub fn retry_after(tries: u32) -> u64 {
    [1, 2, 5, 10, 20, 30][tries.min(5) as usize]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec() -> WindowSpec {
        let server = ServerSpec { name: "d-A1-1".into(), slot: "A1".into(), cwd: "/home/dev/a b".into(), args: vec!["--model".into(), "opus[1m]".into(), "Mach's; gut & \"schnell\"".into()], ..Default::default() };
        WindowSpec { slot: "A1".into(), state: r"C:\s".into(), host: "dev@box".into(), stamp: "0-7-0-ab12".into(), server }
    }

    #[test]
    fn a_connection_the_server_cut_counts_as_no_connection() {
        assert_eq!(ssh_exit(Some(-1)), EXIT_SSH);
        assert_eq!(ssh_exit(Some(EXIT_LOST)), EXIT_LOST);
        assert_eq!(ssh_exit(None), 1);
    }

    #[test]
    fn nothing_from_the_spec_reaches_a_shell_unencoded() {
        let s = spec();
        assert_eq!(decode::<WindowSpec>(&encode(&s)), Some(s.clone()));
        let argv = s.ssh_argv().unwrap();
        let cmd = argv.last().unwrap();
        assert!(cmd.starts_with("~/.local/share/agent-deck/bin/0-7-0-ab12/deck-server attach "));
        assert!(cmd.chars().all(|c| c.is_ascii_alphanumeric() || " ~/.-+=".contains(c)), "{cmd}");
        assert!(WindowSpec { stamp: "a;b".into(), ..spec() }.ssh_argv().is_none());
    }

    #[test]
    fn the_agent_gets_every_hook_the_status_line_and_the_laptops_defaults() {
        let look = json!({"theme": "custom:papier"}).as_object().unwrap().clone();
        let v = ClaudeValues { mode: Some("plan".into()), effort: Some("high".into()), ..Default::default() };
        let s = session_settings(look, &carried_settings(&v), "/h/bin");
        assert_eq!(s["hooks"].as_object().unwrap().len(), HOOKS.len());
        assert_eq!(s["hooks"]["Stop"][0]["hooks"][0]["command"], "\"/h/bin/deck-report\" done || exit 0");
        assert_eq!(s["permissions"]["defaultMode"], "plan");
        assert_eq!((&s["theme"], &s["effortLevel"]), (&json!("custom:papier"), &json!("high")));
        assert!(s.get("ultracode").is_none());
    }

    #[test]
    fn after_a_reboot_the_session_resumes_without_repeating_its_first_prompt() {
        let a = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(resume_args(&a(&["--resume", "alt", "--model", "opus", "Mach weiter"]), "neu"), a(&["--resume", "neu", "--model", "opus"]));
        assert_eq!(resume_args(&a(&["--effort", "high"]), "x"), a(&["--resume", "x", "--effort", "high"]));
    }
}
