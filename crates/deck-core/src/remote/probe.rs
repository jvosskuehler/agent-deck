//! Ist der Server bereit? Ein Shell-Skript fragt einmal alles ab ([`SCRIPT`]), hier wird
//! seine Antwort gelesen und zu einer Liste von Punkten mit dem, was zu tun ist.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::i18n::Lang;

/// Läuft über `sh -s` auf dem Server; `bash -lic`, weil `claude` oft nur im PATH einer
/// Login-Shell steht. Jede Antwortzeile beginnt mit [`MARK`]: Begrüßungen zählen nicht.
pub const SCRIPT: &str = r#"
say() { printf 'agentdeck:%s=%s\n' "$1" "$2"; }
say os "$(uname -s)"
say arch "$(uname -m)"
say home "$HOME"
for p in tmux git curl tar bash; do command -v "$p" >/dev/null 2>&1 && say "$p" yes; done
for m in apt-get dnf zypper pacman apk; do command -v "$m" >/dev/null 2>&1 && { say pkg "$m"; break; }; done
[ "$(loginctl show-user "$(id -un)" -p Linger --value 2>/dev/null)" = yes ] && say linger yes
for d in Repos repos src code projects; do [ -d "$HOME/$d" ] && { say repos "$HOME/$d"; break; }; done
say claude "$(bash -lic 'command -v claude && claude --version' 2>/dev/null </dev/null | tail -1)"
say auth "$(bash -lic 'claude auth status --json || claude auth status' 2>/dev/null </dev/null | tr -d '\n')"
bash -lic 'claude --help' 2>/dev/null </dev/null | grep -q -- --remote-control && say rc yes
say end yes
"#;
const MARK: &str = "agentdeck:";

/// Was der Server geantwortet hat.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Facts {
    pub os: String,
    pub arch: String,
    pub home: String,
    pub tmux: bool,
    pub git: bool,
    pub curl: bool,
    pub tar: bool,
    pub bash: bool,
    pub linger: bool,
    pub package_manager: String,
    /// Vorgeschlagener Repos-Ordner.
    pub repos: String,
    pub claude: String,
    pub login: Login,
    pub remote_control: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Login {
    pub ok: bool,
    /// Bis wann (Unix-Sekunden), soweit Claude es sagt.
    pub until: Option<f64>,
}

/// `claude auth status`: angemeldet, und die Frist noch nicht vorbei. `loggedIn` allein
/// genügt nicht: eine abgelaufene Anmeldung meldet weiter `true`.
pub fn parse_login(json: &str, now: f64) -> Login {
    let from = json.find('{').unwrap_or(0);
    let Ok(v) = serde_json::from_str::<serde_json::Value>(json.get(from..).unwrap_or("")) else { return Login::default() };
    let until = v.get("loginExpiresAt").and_then(|t| match t {
        serde_json::Value::String(s) => crate::isotime::parse_iso(s),
        // Millisekunden, wenn die Zahl für Sekunden zu groß ist.
        n => n.as_f64().map(|n| if n > 1e11 { n / 1000.0 } else { n }),
    });
    let signed_in = v.get("loggedIn").and_then(serde_json::Value::as_bool).unwrap_or(false);
    Login { ok: signed_in && until.is_none_or(|u| u > now), until }
}

/// `None`: die Antwort ist unvollständig (keine sh, Verbindung riss ab).
pub fn parse(out: &str, now: f64) -> Option<Facts> {
    let mut f = Facts::default();
    let mut done = false;
    for (k, v) in out.lines().filter_map(|l| l.trim().strip_prefix(MARK)?.split_once('=')) {
        let v = v.trim();
        match k {
            "os" => f.os = v.into(),
            "arch" => f.arch = v.into(),
            "home" => f.home = v.into(),
            "tmux" => f.tmux = true,
            "git" => f.git = true,
            "curl" => f.curl = true,
            "tar" => f.tar = true,
            "bash" => f.bash = true,
            "linger" => f.linger = true,
            "pkg" => f.package_manager = v.into(),
            "repos" => f.repos = v.into(),
            "claude" => f.claude = v.into(),
            "auth" => f.login = parse_login(v, now),
            "rc" => f.remote_control = true,
            "end" => done = true,
            _ => {}
        }
    }
    (done && super::is_plain_path(&f.home)).then_some(f)
}

/// Was der Knopf neben einem Punkt tut.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum RemoteAction {
    /// Zugang einrichten (Fenster: Server bestätigen, Kennwort einmal eingeben).
    Access,
    InstallClaude,
    Login,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RemoteCheck {
    pub ok: bool,
    /// Ohne diesen Punkt startet kein Agent auf dem Server.
    pub required: bool,
    pub text: String,
    /// Befehl, den man auf dem Server selbst ausführen muss.
    pub command: Option<String>,
    pub action: Option<RemoteAction>,
}

fn install_command(manager: &str, missing: &[&str]) -> String {
    let p = missing.join(" ");
    match manager {
        "dnf" => format!("sudo dnf install -y {p}"),
        "zypper" => format!("sudo zypper install -y {p}"),
        "pacman" => format!("sudo pacman -S --needed {p}"),
        "apk" => format!("sudo apk add {p}"),
        _ => format!("sudo apt-get install -y {p}"),
    }
}

pub fn checks(f: &Facts, lang: Lang) -> Vec<RemoteCheck> {
    let l = |de: &str, en: &str| if lang.is_english() { en.to_string() } else { de.to_string() };
    let item = |ok, required, text| RemoteCheck { ok, required, text, command: None, action: None };
    let mut out = vec![item(true, true, l("Verbindung steht", "Connected"))];
    if f.os != "Linux" || f.arch != "x86_64" {
        out.push(item(false, true, l("Der Server braucht Linux mit x86-64-Prozessor", "The server needs Linux on an x86-64 processor")));
        return out;
    }
    let tools = [("tmux", f.tmux), ("git", f.git), ("curl", f.curl), ("tar", f.tar), ("bash", f.bash)];
    let missing: Vec<&str> = tools.iter().filter(|(_, ok)| !ok).map(|(n, _)| *n).collect();
    if missing.is_empty() {
        out.push(item(true, true, l("Programme sind da", "Programs are installed")));
    } else {
        let command = Some(install_command(&f.package_manager, &missing));
        let text = if lang.is_english() { format!("Missing on the server: {}", missing.join(", ")) } else { format!("Auf dem Server fehlt: {}", missing.join(", ")) };
        out.push(RemoteCheck { command, ..item(false, true, text) });
    }
    if f.claude.is_empty() {
        let action = (f.curl && f.bash).then_some(RemoteAction::InstallClaude);
        out.push(RemoteCheck { action, ..item(false, true, l("Claude Code fehlt auf dem Server", "Claude Code is missing on the server")) });
        return out;
    }
    out.push(item(true, true, l("Claude Code ist da", "Claude Code is installed")));
    if f.login.ok {
        out.push(item(true, true, l("Bei Claude angemeldet", "Signed in to Claude")));
    } else {
        let text = if f.login.until.is_some() { l("Die Anmeldung bei Claude ist abgelaufen", "The Claude sign-in has expired") } else { l("Noch nicht bei Claude angemeldet", "Not signed in to Claude yet") };
        out.push(RemoteCheck { action: Some(RemoteAction::Login), ..item(false, true, text) });
    }
    if !f.linger {
        out.push(RemoteCheck {
            command: Some("sudo loginctl enable-linger $USER".into()),
            ..item(false, false, l("Nach einem Neustart des Servers gehen Sessions erst wieder auf, wenn das Deck läuft", "After a server restart, sessions only come back once the deck is running"))
        });
    }
    out
}

pub fn ready(checks: &[RemoteCheck]) -> bool {
    checks.iter().all(|c| c.ok || !c.required)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = "Welcome!\nagentdeck:os=Linux\nagentdeck:arch=x86_64\nagentdeck:home=/home/dev\nagentdeck:tmux=yes\nagentdeck:git=yes\nagentdeck:curl=yes\nagentdeck:tar=yes\nagentdeck:bash=yes\nagentdeck:pkg=apt-get\nagentdeck:linger=yes\nagentdeck:claude=2.1.325 (Claude Code)\nagentdeck:auth={\"loggedIn\": true}\nagentdeck:end=yes\n";

    #[test]
    fn a_good_server_is_ready_and_an_interrupted_answer_is_none() {
        let f = parse(GOOD, 0.0).unwrap();
        assert!(ready(&checks(&f, Lang::German)));
        assert_eq!(parse(&GOOD.replace("agentdeck:end=yes", ""), 0.0), None);
    }

    #[test]
    fn missing_programs_name_the_command_of_that_distribution() {
        let f = parse(&GOOD.replace("agentdeck:tmux=yes\n", "").replace("apt-get", "dnf"), 0.0).unwrap();
        let c = checks(&f, Lang::German);
        assert!(!ready(&c));
        assert_eq!(c[1].command.as_deref(), Some("sudo dnf install -y tmux"));
    }

    #[test]
    fn an_expired_login_does_not_count_even_if_claude_calls_it_logged_in() {
        let l = parse_login(r#"{"loggedIn": true, "loginExpiresAt": "2026-12-13T10:00:00.000Z"}"#, 1_798_000_000.0);
        assert!(!l.ok && l.until.is_some());
        assert!(parse_login(r#"{"loggedIn": true, "loginExpiresAt": 1799000000000}"#, 1_798_000_000.0).ok);
        assert!(!parse_login("Not logged in", 0.0).ok);
    }

    #[test]
    fn an_optional_point_does_not_block_the_server() {
        let f = parse(&GOOD.replace("agentdeck:linger=yes\n", ""), 0.0).unwrap();
        let c = checks(&f, Lang::English);
        assert!(ready(&c) && c.iter().any(|c| !c.ok));
    }
}
