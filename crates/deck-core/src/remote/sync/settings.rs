//! Welche Einstellungen von Claude mit auf den Server gehen. Nur Bekanntes: in der Datei
//! können Schlüssel stehen, und manches ergibt nur unter Windows Sinn.

use serde_json::{Map, Value};

const CARRIED: [&str; 20] = [
    "language", "model", "effortLevel", "modelSettings", "ultracode", "alwaysThinkingEnabled", "outputStyle", "enableWorkflows", "autoMode", "tui",
    "theme", "attribution", "includeCoAuthoredBy", "cleanupPeriodDays", "autoUpdatesChannel", "skipDangerousModePermissionPrompt", "skipWorkflowUsageWarning",
    "enabledPlugins", "spinnerTipsEnabled", "autoCompactEnabled",
];
/// Kommt in Namen von Umgebungsvariablen vor, die hier bleiben.
const SECRET: [&str; 6] = ["TOKEN", "KEY", "SECRET", "PASSWORD", "CREDENTIAL", "AUTH"];
const WINDOWS_ONLY: [&str; 7] = [".exe", ".ps1", ".cmd", ".bat", "powershell", "pwsh", "wscript"];
/// Hooks des Decks: der Server bringt eigene mit.
const OWN: [&str; 2] = ["deck-report", "deck-statusline"];

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Carried {
    pub settings: Map<String, Value>,
    /// Hooks, die nur unter Windows laufen (Ereignis und Programm).
    pub left: Vec<String>,
}

/// `X:\` oder `X:/`: ein Pfad, den es auf dem Server nicht gibt.
fn has_drive(s: &str) -> bool {
    let b = s.as_bytes();
    b.windows(3).enumerate().any(|(i, w)| w[0].is_ascii_alphabetic() && w[1] == b':' && matches!(w[2], b'\\' | b'/') && (i == 0 || !b[i - 1].is_ascii_alphanumeric()) && b.get(i + 3) != Some(&b'/'))
}

/// Pfade unter dem eigenen Ordner (`home`, Windows) auf `to` umschreiben, in beiden Schreibweisen.
fn at_home(text: &str, home: &str, to: &str) -> String {
    let home = home.trim_end_matches(['\\', '/']);
    if home.is_empty() {
        return text.to_string();
    }
    let norm = |s: &str| s.replace('/', "\\").to_ascii_lowercase();
    let (low, want) = (norm(text), norm(home));
    let (mut out, mut at) = (String::new(), 0);
    while let Some(i) = low[at..].find(&want).map(|i| i + at) {
        out.push_str(&text[at..i]);
        out.push_str(to);
        let rest = &text[i + want.len()..];
        let end = rest.find(['"', '\'', ' ', ';', '\n']).unwrap_or(rest.len());
        out.push_str(&rest[..end].replace('\\', "/"));
        at = i + want.len() + end;
    }
    out.push_str(&text[at..]);
    out
}

/// Ein Hook-Kommando für Linux; `None` = läuft nur unter Windows.
fn command(cmd: &str, home: &str) -> Option<String> {
    // In einfachen Anführungszeichen ersetzt die Shell `$HOME` nicht.
    let quoted = cmd.contains('\'') && at_home(cmd, home, "") != cmd;
    let mut c = at_home(cmd, home, "$HOME");
    let low = c.to_lowercase();
    if quoted || has_drive(&c) || WINDOWS_ONLY.iter().any(|w| low.contains(w)) {
        return None;
    }
    for old in ["python ", "py "] {
        if let Some(rest) = c.strip_prefix(old) {
            c = format!("python3 {rest}");
        }
    }
    Some(c)
}

fn program(cmd: &str) -> String {
    let name = |t: &str| t.trim_matches(['"', '\'']).rsplit(['\\', '/']).next().unwrap_or(t).to_string();
    let words = cmd.split_whitespace().map(name).filter(|w| !w.starts_with('-'));
    words.clone().find(|w| w.contains('.')).or_else(|| words.clone().next()).unwrap_or_default()
}

fn hooks(all: &Map<String, Value>, home: &str, left: &mut Vec<String>) -> Map<String, Value> {
    let mut out = Map::new();
    for (event, groups) in all {
        let mut kept = Vec::new();
        for g in groups.as_array().into_iter().flatten() {
            let mut list = Vec::new();
            for h in g.get("hooks").and_then(Value::as_array).into_iter().flatten() {
                let Some(cmd) = h.get("command").and_then(Value::as_str) else {
                    list.push(h.clone());
                    continue;
                };
                if OWN.iter().any(|o| cmd.contains(o)) {
                    continue;
                }
                match command(cmd, home).filter(|_| h.get("shell").and_then(Value::as_str) != Some("powershell")) {
                    Some(c) => {
                        let mut h = h.clone();
                        h["command"] = c.into();
                        list.push(h);
                    }
                    None => left.push(format!("{event}: {}", program(cmd))),
                }
            }
            if !list.is_empty() {
                let mut g = g.clone();
                g["hooks"] = list.into();
                kept.push(g);
            }
        }
        if !kept.is_empty() {
            out.insert(event.clone(), kept.into());
        }
    }
    out
}

fn permissions(p: &Map<String, Value>, home: &str, there: &str) -> Map<String, Value> {
    let mut out = p.clone();
    for (_, v) in out.iter_mut() {
        if let Value::Array(a) = v {
            for e in a.iter_mut() {
                if let Some(s) = e.as_str().map(|s| at_home(s, home, there)) {
                    *e = s.into();
                }
            }
            a.retain(|e| e.as_str().is_none_or(|s| !has_drive(s) && !s.contains('\\')));
        }
    }
    out
}

/// `home` = eigener Ordner unter Windows, `there` = der auf dem Server.
pub fn carried(laptop: &Map<String, Value>, home: &str, there: &str) -> Carried {
    let mut out = Carried::default();
    for k in CARRIED {
        if let Some(v) = laptop.get(k) {
            out.settings.insert(k.into(), v.clone());
        }
    }
    let object = |k: &str| laptop.get(k).and_then(Value::as_object);
    if let Some(p) = object("permissions") {
        out.settings.insert("permissions".into(), permissions(p, home, there).into());
    }
    if let Some(e) = object("env") {
        let harmless = |k: &str, v: &Value| !SECRET.iter().any(|s| k.to_uppercase().contains(s)) && v.as_str().is_none_or(|v| !has_drive(v) && !v.contains('\\'));
        let env: Map<String, Value> = e.iter().filter(|(k, v)| harmless(k, v)).map(|(k, v)| (k.clone(), v.clone())).collect();
        out.settings.insert("env".into(), env.into());
    }
    if let Some(h) = object("hooks") {
        let mut left = Vec::new();
        out.settings.insert("hooks".into(), hooks(h, home, &mut left).into());
        out.left = left;
    }
    out
}

/// Übernehmen, was der Laptop schickt. `before` = was er beim letzten Mal schickte: was seither
/// wegfiel, geht auch hier. Alles andere gehört dem Server.
pub fn merged(own: &Map<String, Value>, before: &Map<String, Value>, now: &Map<String, Value>) -> Map<String, Value> {
    let mut out = own.clone();
    for k in before.keys().filter(|k| !now.contains_key(*k)) {
        if own.get(k) == before.get(k) {
            out.remove(k);
        }
    }
    out.extend(now.clone());
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const HOME: &str = r"C:\Users\Jö\";

    fn map(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn keys_paths_and_unknown_settings_stay_on_the_laptop() {
        let c = carried(
            &map(json!({
                "language": "german", "apiKeyHelper": "x", "statusLine": {}, "somethingNew": 1,
                "env": {"A": "1", "MY_TOKEN": "geheim", "P": r"C:\x"},
                "permissions": {"defaultMode": "plan", "allow": ["Bash(git:*)", r"Read(D:\x\**)"], "additionalDirectories": [r"C:\Users\Jö\vaults\kb"]},
            })),
            HOME,
            "/home/j",
        );
        assert_eq!(
            Value::Object(c.settings),
            json!({"language": "german", "permissions": {"defaultMode": "plan", "allow": ["Bash(git:*)"], "additionalDirectories": ["/home/j/vaults/kb"]}, "env": {"A": "1"}})
        );
    }

    #[test]
    fn hooks_go_along_when_linux_can_run_them() {
        let h = |c: &str| json!([{"matcher": "*", "hooks": [{"type": "command", "command": c}]}]);
        let c = carried(
            &map(json!({"hooks": {
                "SessionStart": h("KB=\"${KB:-$HOME/kb}\"; bash \"$KB/sync.sh\"; echo https://x.example/a"),
                "PermissionRequest": h(r#"python "C:\Users\JÖ\.claude\scripts\ja.py" --x"#.replace('Ö', "ö").as_str()),
                "PreToolUse": h("\"C:/Users/Jö/AppData/Local/claude-agent-deck/bin/deck-report.exe\" running || exit 0"),
                "Stop": h("pwsh -File C:/Users/Jö/laut.ps1"),
                "Notification": h("C:/tools/ding"),
            }})),
            HOME,
            "/home/j",
        );
        let hooks = &c.settings["hooks"];
        assert_eq!(hooks["PermissionRequest"][0]["hooks"][0]["command"], "python3 \"$HOME/.claude/scripts/ja.py\" --x");
        assert!(hooks["SessionStart"][0]["hooks"][0]["command"].as_str().unwrap().contains("https://x.example/a"));
        assert_eq!(hooks.as_object().unwrap().len(), 2, "{hooks}");
        assert_eq!(c.left, ["Stop: laut.ps1", "Notification: ding"]);
    }

    #[test]
    fn the_server_keeps_its_own_settings_and_loses_only_what_came_from_the_laptop() {
        let own = map(json!({"a": 1, "theme": "dark", "tui": "x", "model": "eigenes"}));
        let out = merged(&own, &map(json!({"tui": "x", "model": "alt"})), &map(json!({"theme": "light"})));
        assert_eq!(Value::Object(out), json!({"a": 1, "theme": "light", "model": "eigenes"}));
    }
}
