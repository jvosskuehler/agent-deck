//! Server, die der Laptop schon kennt: die Einträge aus `~/.ssh/config`, als Vorschläge
//! für das Feld „Server“.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::host::Host;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct KnownServer {
    /// Was in das Feld kommt.
    pub host: String,
    /// Alle Namen des Eintrags.
    pub names: Vec<String>,
    /// Die Adresse dahinter; leer, wenn der Name selbst die Adresse ist.
    pub address: String,
    /// Nur über einen anderen Server zu erreichen, meist eine VM: erst beim Tippen zeigen.
    pub behind: bool,
}

/// Schlüsselwort (klein) und Rest einer Zeile; `ssh` erlaubt auch `Wort=Wert`.
fn split(line: &str) -> Option<(String, &str)> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let at = line.find(|c: char| c.is_whitespace() || c == '=')?;
    let value = line[at..].trim_start_matches(|c: char| c.is_whitespace() || c == '=').trim();
    Some((line[..at].to_lowercase(), value))
}

/// Die Dateien, die `text` mit `Include` einbindet, wie geschrieben.
pub fn includes(text: &str) -> Vec<String> {
    let lines = text.lines().filter_map(split).filter(|(k, _)| k == "include");
    lines.flat_map(|(_, v)| v.split_whitespace().map(|p| p.trim_matches('"').to_string()).collect::<Vec<_>>()).collect()
}

/// Die Server aus einer Konfiguration, direkt erreichbare zuerst. Muster (`*`) sind keine
/// Server, und Einträge mit `User git` sind Ablagen für Code.
pub fn servers(text: &str) -> Vec<KnownServer> {
    let mut all: Vec<(KnownServer, bool)> = Vec::new();
    let mut inside = false;
    for (key, value) in text.lines().filter_map(split) {
        let value = value.trim_matches('"');
        if key == "host" || key == "match" {
            let names: Vec<String> = value.split_whitespace().map(|n| n.trim_matches('"')).filter(|n| key == "host" && Host::parse(n).is_ok()).map(String::from).collect();
            inside = !names.is_empty();
            if inside {
                all.push((KnownServer { host: names[0].clone(), names, ..Default::default() }, false));
            }
            continue;
        }
        let Some((s, git)) = all.last_mut().filter(|_| inside) else { continue };
        match key.as_str() {
            "hostname" if s.address.is_empty() && !s.names.iter().any(|n| n == value) => s.address = value.into(),
            "proxyjump" | "proxycommand" => s.behind = !value.eq_ignore_ascii_case("none"),
            "user" => *git = value == "git",
            _ => {}
        }
    }
    let mut out: Vec<KnownServer> = Vec::new();
    for (s, git) in all {
        if !git && !out.iter().any(|o| o.host == s.host) {
            out.push(s);
        }
    }
    out.sort_by_key(|s| s.behind);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn servers_reached_through_another_come_last_and_patterns_and_code_hosts_never() {
        let text = "Include config.d/* \"work conf\"\nHost vm1\n  HostName 10.0.0.7\n  ProxyJump box\n\n# Kommentar\nHost box big 10.8.0.1\n\thostname = box.example.net\n  User dev\nHost github.com\n  User git\nHost *\n  ProxyJump none\nHost !x\nMatch user root\n  HostName falsch\nhost plain\n  HostName plain\n";
        let s = servers(text);
        assert_eq!(s.iter().map(|s| s.host.as_str()).collect::<Vec<_>>(), ["box", "plain", "vm1"]);
        assert_eq!((s[0].names.len(), s[0].address.as_str(), s[0].behind), (3, "box.example.net", false));
        assert_eq!(s[1].address, "", "der Name ist schon die Adresse");
        assert!(s[2].behind);
    }

    #[test]
    fn an_include_is_found_and_a_name_ssh_would_read_as_a_switch_is_not_offered() {
        assert_eq!(includes("Include config.d/*\ninclude=~/x\n# Include nein"), ["config.d/*", "~/x"]);
        assert_eq!(servers("Host -oProxyCommand=x a;b\n  HostName y"), []);
        assert_eq!(servers(""), []);
    }
}
