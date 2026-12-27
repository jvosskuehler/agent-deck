//! Die Regel zum Fortschritt, die `deck-report` einem Agenten beim SessionStart mitgibt.
//!
//! Claude Code nimmt die Ausgabe eines SessionStart-Hooks in den Kontext der Session auf.
//! Nur dort und nur auf Wunsch der App (Datei `standby_rule.on` im App-Ordner) gibt
//! `deck-report` etwas aus; bei jedem anderen Event bleibt stdout leer, denn dort wäre
//! eine Ausgabe eine Entscheidung (PermissionRequest) oder Text im Chat.

use std::ffi::OsStr;
use std::path::Path;

use deck_core::chats::post::Post;
use deck_core::chats::{self, Place};
use deck_core::paths::STANDBY_RULE_FILE;
use deck_core::remote::moving::NOTE;
use deck_core::text::shell_path;
use serde_json::{Map, Value, json};

use crate::env::HookEnv;

const RULE: &str = "Agent Deck progress: when you start work that will take more than about ten minutes (a long test or benchmark series, a multi-step change, work with several subagents), record a plan once with `{cmd} progress plan \"<step>:<weight>\" …` (3 to 8 steps, weight = expected share of the time), then run `{cmd} progress done <number>` each time a step is finished and `{cmd} progress clear` when the work is done or abandoned. Skip this for short tasks. Never wait or poll just to report progress.";

/// Der Text der Regel mit dem Aufruf, der in der Shell des Agenten wirklich läuft.
pub fn rule_text(command: &str) -> String {
    RULE.replace("{cmd}", command)
}

fn same_dir(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| {
        let s = p.to_string_lossy().replace('\\', "/").trim_end_matches('/').to_string();
        if cfg!(windows) { s.to_lowercase() } else { s }
    };
    norm(a) == norm(b)
}

/// Wie der Agent dieses Programm aufruft. Liegt sein Ordner auf dem PATH, reicht der
/// Name. Sonst (der Normalfall: die Hooks stehen mit absolutem Pfad in der settings.json,
/// der Ordner ist nicht auf dem PATH) der ganze Pfad mit Vorwärts-Schrägstrichen, wie in
/// den Hook-Einträgen. `to_shell` rechnet ihn für die Shell des Agenten um (WSL).
pub fn agent_command(exe: Option<&Path>, path_var: Option<&OsStr>, to_shell: impl Fn(&str) -> Option<String>) -> String {
    const NAME: &str = "deck-report";
    let Some(exe) = exe else { return NAME.into() };
    let on_path = exe.parent().is_some_and(|dir| path_var.is_some_and(|v| std::env::split_paths(v).any(|p| same_dir(&p, dir))));
    if on_path {
        return NAME.into();
    }
    let full = exe.to_string_lossy().replace('\\', "/");
    shell_path(&to_shell(&full).unwrap_or(full))
}

/// Auf welcher Seite der Brücke dieser Chat läuft; `None` = es gibt keine. In WSL fehlt
/// `deck-chat`.
fn bridge(env: &HookEnv) -> Option<Place> {
    if env.wsl.is_some() {
        return None;
    }
    // Auf dem Server ist `app_dir` der Ordner der Sitzung: `<Basis>/sessions/<name>`.
    let there = env.app_dir.parent().and_then(Path::parent).is_some_and(|base| env.app_dir.parent() == Some(&base.join("sessions")) && base.join(chats::DIR).is_dir());
    if there {
        return Some(Place::Server);
    }
    Post::new(env.app_dir.join(chats::DIR)).is_known().then_some(Place::Laptop)
}

/// Was `deck-report` für dieses Event ausgibt: beim SessionStart eines Deck-Agenten mit
/// gewünschter Regel oder nach einem Umzug auf den Server das JSON für Claude Code, sonst nichts. Jeder SessionStart zählt,
/// auch nach `/clear` und Compact: dort ist die Regel aus dem Kontext gefallen.
pub fn output(env: &HookEnv, data: &Map<String, Value>, command: &str) -> Option<String> {
    env.resolve_slot()?;
    if data.get("hook_event_name").and_then(Value::as_str) != Some("SessionStart") {
        return None;
    }
    let rule = env.app_dir.join(STANDBY_RULE_FILE).is_file().then(|| rule_text(command));
    // Nur auf dem Server: dort liegt der Hinweis im Ordner der Sitzung.
    let moved = std::fs::read_to_string(env.app_dir.join(NOTE)).ok().filter(|t| !t.trim().is_empty());
    let chats = bridge(env).map(|place| chats::command::rule(&command.replacen("deck-report", chats::COMMAND, 1), place));
    let text = rule.into_iter().chain(chats).chain(moved).collect::<Vec<_>>().join("\n\n");
    if text.is_empty() {
        return None;
    }
    let out = json!({"hookSpecificOutput": {"hookEventName": "SessionStart", "additionalContext": text}}).to_string();
    Some(ascii_json(&out))
}

/// Alles außerhalb von ASCII als `\uXXXX`: so kommt ein Pfad mit Umlaut heil an, gleich
/// mit welcher Codepage die Ausgabe gelesen wird. (Außerhalb von Zeichenketten steht in
/// JSON ohnehin nur ASCII.)
fn ascii_json(json: &str) -> String {
    let mut out = String::with_capacity(json.len());
    for c in json.chars() {
        if c.is_ascii() {
            out.push(c);
        } else {
            let mut units = [0u16; 2];
            for u in c.encode_utf16(&mut units) {
                out.push_str(&format!("\\u{u:04x}"));
            }
        }
    }
    out
}

/// [`agent_command`] für diesen Prozess.
pub fn own_command(env: &HookEnv) -> String {
    let exe = std::env::current_exe().ok();
    let path = std::env::var_os("PATH");
    // Die `.exe` über Interop aus WSL heraus: der Agent sitzt in der Distro und braucht
    // den Linux-Pfad (`/mnt/c/…`).
    let in_distro = |p: &str| env.wsl.as_ref().filter(|_| !crate::env::NATIVE_LINUX).and_then(|w| w.to_linux(p));
    agent_command(exe.as_deref(), path.as_deref(), in_distro)
}
