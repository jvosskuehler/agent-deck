//! Agenten auf einem Linux-Server: die rechenbaren Teile.
//!
//! Im Remote-Modus läuft `claude` auf dem Server in `tmux`; im Fenster auf dem Laptop
//! steht nur `deck-remote.exe` mit einer ssh-Verbindung. Bricht sie ab, arbeitet der Agent
//! weiter, und das Fenster verbindet sich wieder.
//!
//! * [`accounts`]: die Claude-Konten des Laptops auf dem Server.
//! * [`host`]: Adresse des Servers und die Argumente für `ssh`.
//! * [`keys`]: zerteilt angekommene Tasten wieder zusammensetzen.
//! * [`launch`]: was Fenster und Server zum Start bekommen.
//! * [`moving`]: ein Chat zieht vom Laptop auf den Server um.
//! * [`slots`]: welche Sitzung auf dem Server zu welchem Slot gehört.
//! * [`proto`]: was Server und Deck über die ständige Verbindung austauschen.
//! * [`probe`]: Prüfung des Servers im Einstellungsfenster.
//! * [`ssh_config`]: Server, die der Laptop schon kennt, als Vorschläge.
//! * [`sync`]: gleiche Regeln, Erinnerungen und Projekte auf beiden Seiten.
//!
//! **Spiegel.** Hooks und Transcripts liegen auf dem Server. Der Server schickt, was sich
//! ändert, und das Deck legt es unter `<App-Ordner>\remote\<Server>\…` ab, Pfad für Pfad
//! ([`Remote::to_windows`]). So lesen Titel, Kosten und Zusammenfassung wie sonst auch.

pub mod accounts;
pub mod choice;
pub mod host;
pub mod keys;
pub mod launch;
pub mod crew;
pub mod moving;
pub mod probe;
pub mod proto;
pub mod slots;
pub mod ssh_config;
pub mod sync;
pub mod view;

use serde_json::{Map, Value, json};

use crate::deck_settings as ds;
use host::Host;

/// Schlüssel in `deck_settings.json`: Liste der Server (heute gilt der erste).
pub const SERVERS: &str = "remote_servers";
/// Starten neue Agenten auf dem Server?
pub const MODE: &str = "remote_mode";
/// Kennung dieses Decks auf dem Server: mehrere Rechner dürfen denselben benutzen.
pub const DECK_ID: &str = "remote_deck_id";

/// Ein eingerichteter Server.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Remote {
    pub host: Host,
    /// `$HOME` auf dem Server.
    pub home: String,
    /// Ordner der Repos auf dem Server (Linux-Pfad).
    pub repos_root: String,
    /// Wurzel des Spiegels (Windows-Pfad, ohne Schluss-`\`).
    pub mirror: String,
    /// Kennt das `claude` dort `--remote-control`?
    pub remote_control: bool,
}

/// Zeichen, die ein Windows-Dateiname nicht enthalten darf, und das Fluchtzeichen selbst.
fn needs_escape(c: char) -> bool {
    matches!(c, '%' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control()
}

fn escape(part: &str) -> String {
    let mut out = String::with_capacity(part.len());
    let last = part.chars().count().saturating_sub(1);
    for (i, c) in part.chars().enumerate() {
        // Windows schneidet Punkt und Leerzeichen am Ende stillschweigend ab.
        if needs_escape(c) || (i == last && matches!(c, '.' | ' ')) {
            out.push_str(&format!("%{:02X}", c as u32));
        } else {
            out.push(c);
        }
    }
    out
}

fn unescape(part: &str) -> String {
    let mut out = String::with_capacity(part.len());
    let mut rest = part;
    while let Some(i) = rest.find('%') {
        out.push_str(&rest[..i]);
        let code = rest.get(i + 1..i + 3).and_then(|h| u32::from_str_radix(h, 16).ok()).and_then(char::from_u32);
        match code {
            Some(c) => {
                out.push(c);
                rest = &rest[i + 3..];
            }
            None => {
                out.push('%');
                rest = &rest[i + 1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Ein absoluter Linux-Pfad ohne `.` und `..`. Nur solche nimmt der Spiegel an: ein
/// Server darf nicht bestimmen, dass das Deck außerhalb des Spiegels schreibt.
pub fn is_plain_path(p: &str) -> bool {
    p.starts_with('/') && !p.contains('\0') && p.split('/').all(|c| c != ".." && c != ".")
}

/// Der Linux-Pfad `p` unterhalb von `root` (Windows-Pfad).
fn under(root: &str, p: &str) -> String {
    let mut out = root.to_string();
    for part in p.split('/').filter(|c| !c.is_empty()) {
        out.push('\\');
        out.push_str(&escape(part));
    }
    out
}

impl Remote {
    /// Aus `deck_settings.json`; `None` ohne brauchbaren Eintrag. `app_dir` = App-Ordner.
    pub fn from_settings(s: &Map<String, Value>, app_dir: &str) -> Option<Remote> {
        let e = s.get(SERVERS)?.as_array()?.first()?.as_object()?;
        let (host, home) = (Host::parse(&ds::text(e, "host")).ok()?, ds::text(e, "home"));
        if !is_plain_path(&home) {
            return None;
        }
        let mut root = ds::text(e, "repos_root").trim_end_matches('/').to_string();
        if !is_plain_path(&root) {
            root = home.clone();
        }
        let mirror = format!("{}\\remote\\{}", app_dir.trim_end_matches(['\\', '/']), host.key());
        Some(Remote { host, home: home.trim_end_matches('/').to_string(), repos_root: root, mirror, remote_control: e.get("remote_control").and_then(Value::as_bool).unwrap_or(false) })
    }

    pub fn to_entry(host: &Host, home: &str, repos_root: &str, remote_control: bool) -> Value {
        json!({"host": host.to_string(), "home": home, "repos_root": repos_root, "remote_control": remote_control})
    }

    /// Linux-Pfad → Platz im Spiegel. Was kein sauberer Linux-Pfad ist, bleibt.
    pub fn to_windows(&self, p: &str) -> String {
        if !is_plain_path(p) {
            return p.to_string();
        }
        under(&self.mirror, p)
    }

    /// Platz im Spiegel → Linux-Pfad; ein Linux-Pfad bleibt. `None`: liegt woanders.
    pub fn to_linux(&self, p: &str) -> Option<String> {
        let p = p.trim();
        if is_plain_path(p) && !p.starts_with("//") {
            return Some(p.to_string());
        }
        let norm = |s: &str| s.replace('/', "\\");
        let (path, root) = (norm(p), norm(&self.mirror));
        let head = path.get(..root.len())?;
        if !head.eq_ignore_ascii_case(&root) {
            return None;
        }
        let rest = &path[root.len()..];
        if !rest.is_empty() && !rest.starts_with('\\') {
            return None;
        }
        let parts: Vec<String> = rest.split('\\').filter(|c| !c.is_empty()).map(unescape).collect();
        let out = format!("/{}", parts.join("/"));
        is_plain_path(&out).then_some(out)
    }

    /// Claudes Transcripts im Spiegel.
    pub fn projects_dir(&self) -> String {
        self.to_windows(&format!("{}/.claude/projects", self.home))
    }

    /// Verbrauch aller Transcripts dort, gekürzt (`costs::slim`), aufgebaut wie `projects`.
    pub fn costs_dir(&self) -> String {
        format!("{}\\costs", self.mirror)
    }

    /// Platz eines Transcripts (Pfad unter `projects`) in [`Remote::costs_dir`]; `None`: kein sauberer Pfad.
    pub fn cost_file(&self, path: &str) -> Option<String> {
        let p = format!("/{path}");
        (is_plain_path(&p) && p.ends_with(".jsonl")).then(|| under(&self.costs_dir(), &p))
    }
}

/// Eine Zustandsdatei vom Server so, wie das Deck sie liest: Pfade in den Spiegel, der
/// Slot des Decks (nach einem Umzug heißt er dort noch anders) und `ts` auf der Uhr des
/// Laptops. `None`: kein JSON-Objekt.
pub fn localize_state(text: &str, slot: &str, remote: &Remote, clock_offset: f64) -> Option<Value> {
    let Ok(Value::Object(mut m)) = serde_json::from_str(text) else { return None };
    for key in ["cwd", "transcript", "transcript_path"] {
        if let Some(p) = m.get(key).and_then(Value::as_str).map(|p| remote.to_windows(p)) {
            m.insert(key.into(), p.into());
        }
    }
    if m.contains_key("slot") {
        m.insert("slot".into(), slot.into());
    }
    if let Some(ts) = m.get("ts").and_then(Value::as_f64) {
        m.insert("ts".into(), (ts + clock_offset).into());
    }
    Some(Value::Object(m))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn remote() -> Remote {
        let s = json!({"remote_servers": [{"host": "dev@box", "home": "/home/dev", "repos_root": "/home/dev/repos/"}]});
        Remote::from_settings(s.as_object().unwrap(), r"C:\Users\x\AppData\Local\claude-agent-deck").unwrap()
    }

    #[test]
    fn a_path_goes_into_the_mirror_and_back_unchanged() {
        let r = remote();
        assert_eq!(r.repos_root, "/home/dev/repos");
        assert_eq!(r.to_windows("/home/dev/repos/api"), r"C:\Users\x\AppData\Local\claude-agent-deck\remote\dev@box\home\dev\repos\api");
        for p in ["/home/dev/a b/c", "/srv/x:y/50%/z.", "/home/dev/.claude/projects/-home-dev/a.jsonl", "/"] {
            assert_eq!(r.to_linux(&r.to_windows(p)).as_deref(), Some(p));
        }
        let shouting = r.to_windows("/home/dev").replace("claude-agent-deck", "CLAUDE-AGENT-DECK").replace('\\', "/");
        assert_eq!(r.to_linux(&shouting).as_deref(), Some("/home/dev"));
    }

    #[test]
    fn nothing_outside_the_mirror_is_a_server_path() {
        let r = remote();
        assert_eq!(r.to_linux(r"C:\Repos\api"), None);
        assert_eq!(r.to_linux(&format!("{}x\\home", r.mirror)), None);
        assert_eq!(r.to_windows("/home/../../x"), "/home/../../x", "nie über die Wurzel hinaus");
        assert!(!is_plain_path("relativ/x") && !is_plain_path("/a/./b"));
    }

    #[test]
    fn without_a_home_there_is_no_server() {
        let s = json!({"remote_servers": [{"host": "box"}]});
        assert_eq!(Remote::from_settings(s.as_object().unwrap(), "C:\\a"), None);
        assert_eq!(Remote::from_settings(&Map::new(), "C:\\a"), None);
    }

    #[test]
    fn a_state_file_gets_the_decks_slot_paths_and_clock() {
        let r = remote();
        let v = localize_state(r#"{"slot":"A1","ts":100.5,"cwd":"/home/dev/repos","status":"done"}"#, "B3", &r, -2.0).unwrap();
        assert_eq!(v["slot"], "B3");
        assert_eq!(v["ts"], 98.5);
        assert_eq!(v["cwd"], r.to_windows("/home/dev/repos"));
        assert!(localize_state("[1]", "A1", &r, 0.0).is_none());
    }
}
