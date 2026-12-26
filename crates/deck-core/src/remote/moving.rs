//! Ein Chat zieht vom Laptop auf den Server um: was mitkommt und wie Ordner dort heißen.
//!
//! Das Deck fragt erst, welche Commits der Server schon hat ([`Ask`]), und schickt dann ein
//! `tar` mit [`FILE`] ([`MoveIn`]), dem Gespräch ([`LOG`], [`COMPANION`]) und je Checkout, was
//! dort fehlt ([`pack_name`]). Der Server antwortet mit [`Landed`]. Auf dem Laptop bleibt alles
//! liegen.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::crew::Stay;
use crate::start_folders::folder_name;
use crate::worker::args::Spec;

/// Angaben im `tar`.
pub const FILE: &str = "move.json";
pub const LOG: &str = "session.jsonl";
/// Verläufe der Unteragenten und große Werkzeugausgaben (`claude::session_copy`).
pub const COMPANION: &str = "companion";
/// Unter diesem Ref reisen die Commits.
pub const REF: &str = "refs/agent-deck/move";
/// Datei im Ordner einer Sitzung auf dem Server: der Hinweis für `claude` beim SessionStart.
pub const NOTE: &str = "moved.md";
/// Vor der Antwort des Servers auf stdout (davor kann eine Login-Shell grüßen).
pub const ANSWER: &str = "agentdeck:move=";

pub fn pack_name(i: usize) -> String {
    format!("{i}.pack")
}

/// Ein Checkout, in dem der Chat arbeitet.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Checkout {
    /// Ordner auf dem Laptop.
    pub from: String,
    /// Derselbe unter dem Repos-Ordner, mit `/`.
    pub path: String,
    /// Der Haupt-Checkout dazu; gleich `path`, wenn er es selbst ist.
    pub main: String,
    /// Ohne Zugangsdaten ([`without_login`]).
    pub origin: String,
    /// Leer = ohne Branch.
    pub branch: String,
    pub head: String,
    /// Commit mit dem nicht Committeten; leer = es gab nichts.
    pub work: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Ask {
    pub repos_root: String,
    /// [`Checkout::main`] und [`Checkout::origin`].
    pub mains: Vec<(String, String)>,
}

/// Je Eintrag aus [`Ask::mains`] die Commits, die der Server schon hat.
pub type Known = Vec<Vec<String>>;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MoveIn {
    pub session: String,
    /// Der Startordner des Chats und der Repos-Ordner auf dem Laptop.
    pub start: String,
    pub local_root: String,
    pub repos_root: String,
    pub checkouts: Vec<Checkout>,
    /// Checkouts, die der Laptop nicht einpacken konnte.
    #[serde(default)]
    pub left: Vec<Placed>,
    /// Arbeiter, die auf dem Laptop weiterlaufen.
    pub workers: Vec<String>,
    /// Arbeiter, die mitkommen (`remote::crew`), noch mit den Pfaden des Laptops.
    #[serde(default)]
    pub crew: Vec<Spec>,
}

/// Wo ein Checkout auf dem Server steht.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Placed {
    pub from: String,
    /// Leer = er kam nicht an, warum steht in `problem`.
    pub to: String,
    /// Der Branch dort; leer = ohne.
    pub branch: String,
    pub dirty: bool,
    #[serde(default)]
    pub problem: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Landed {
    /// Arbeitsordner des Chats auf dem Server.
    pub cwd: String,
    pub placed: Vec<Placed>,
    /// Arbeiter, die dort weitermachen, sobald der Chat dort aufgeht.
    #[serde(default)]
    pub crew: Vec<String>,
    #[serde(default)]
    pub stay: Vec<Stay>,
}

fn parts(p: &str) -> Vec<&str> {
    p.trim().split(['\\', '/']).filter(|c| !c.is_empty()).collect()
}

/// Der Weg von `root` zu `path` (Windows-Pfade); leer = derselbe, `None` = liegt nicht darin.
pub fn below(path: &str, root: &str) -> Option<String> {
    let (p, r) = (parts(path), parts(root));
    let inside = !r.is_empty() && p.len() >= r.len() && p.iter().zip(&r).all(|(a, b)| a.to_lowercase() == b.to_lowercase());
    inside.then(|| p[r.len()..].join("/"))
}

/// Platz eines Checkouts unter dem Repos-Ordner des Servers. Liegt er woanders, zählt sein Name.
pub fn relative(path: &str, root: &str) -> String {
    below(path, root).filter(|r| !r.is_empty()).unwrap_or_else(|| folder_name(path))
}

/// `https://name:geheim@host/x` → `https://host/x`: was in der Adresse an Zugang steckt, reist nie.
pub fn without_login(origin: &str) -> String {
    let Some((scheme, rest)) = origin.trim().split_once("://").filter(|(s, _)| s.starts_with("http")) else { return origin.trim().into() };
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    format!("{scheme}://{}/{path}", host.rsplit('@').next().unwrap_or(host))
}

/// Dasselbe Repo, gleich ob über https oder ssh geholt?
pub fn same_origin(a: &str, b: &str) -> bool {
    let key = |o: &str| {
        let o = o.trim().to_lowercase();
        let o = o.split_once("://").map_or(o.as_str(), |(_, r)| r);
        let o = o.split_once('@').map_or(o, |(_, r)| r).replace(':', "/");
        o.trim_end_matches('/').trim_end_matches(".git").to_string()
    };
    key(a) == key(b)
}

impl MoveIn {
    /// Der Platz eines Ordners vom Laptop auf dem Server: im tiefsten Checkout, der ihn
    /// enthält, sonst unter dem Repos-Ordner. `None` = den gibt es dort nicht.
    pub fn there(&self, path: &str, placed: &[Placed]) -> Option<String> {
        let roots = placed.iter().filter(|p| !p.to.is_empty()).map(|p| (p.from.as_str(), p.to.as_str())).chain([(self.local_root.as_str(), self.repos_root.as_str())]);
        let best = roots.filter_map(|(from, to)| Some((parts(from).len(), below(path, from)?, to))).max_by_key(|(n, ..)| *n);
        best.map(|(_, rest, to)| if rest.is_empty() { to.to_string() } else { format!("{}/{rest}", to.trim_end_matches('/')) })
    }

    /// Das Gespräch mit den Ordnern des Servers im Feld `cwd` jeder Zeile: danach richtet
    /// sich `claude` beim Fortsetzen. Was gesagt wurde, bleibt, wie es war.
    pub fn log_there(&self, log: &str, cwd: &str, placed: &[Placed]) -> String {
        const KEY: &str = "\"cwd\":";
        let mut out = String::with_capacity(log.len());
        let mut rest = log;
        // In Texten steht das Feld mit `\"`, es trifft also nur die Zeile selbst.
        while let Some(at) = rest.find(KEY) {
            let (head, tail) = rest.split_at(at + KEY.len());
            out.push_str(head);
            let mut values = serde_json::Deserializer::from_str(tail).into_iter::<Value>();
            match values.next() {
                Some(Ok(Value::String(old))) => {
                    let new = if old.starts_with('/') { old } else { self.there(&old, placed).unwrap_or_else(|| cwd.to_string()) };
                    out.push_str(&Value::from(new).to_string());
                    rest = &tail[values.byte_offset()..];
                }
                _ => rest = tail,
            }
        }
        out.push_str(rest);
        out
    }

    /// Was sich für `who` mit dem Umzug geändert hat.
    pub(super) fn changed(&self, who: &str, landed: &Landed) -> String {
        let mut out = format!(
            "Agent Deck moved {who} from the user's Windows laptop to a Linux server. You now run on the server: use bash and Linux paths. PowerShell, Windows programs, windows on the user's screen and the laptop's files are out of reach.\n\nPaths from earlier in this conversation are now:\n- {} -> {}\n",
            self.local_root, self.repos_root
        );
        for p in &landed.placed {
            if p.to.is_empty() {
                out.push_str(&format!("- {}: did NOT arrive ({}). The only copy is on the laptop, tell the user before you work on it.\n", p.from, p.problem));
                continue;
            }
            let on = if p.branch.is_empty() { "detached HEAD".to_string() } else { format!("branch {}", p.branch) };
            let dirty = if p.dirty { ", with the uncommitted changes" } else { "" };
            let why = if p.problem.is_empty() { String::new() } else { format!("; {}", p.problem) };
            out.push_str(&format!("- {} -> {} ({on}{dirty}{why})\n", p.from, p.to));
        }
        out.push_str("\nEverything else below the repos folder may be missing or at another commit there: check before you rely on it. Files that git ignores (.env, node_modules, build output) and folders outside git did not come along. Background commands and subagents from before have ended.");
        out
    }

    /// Was `claude` nach dem Umzug wissen muss. Kommt als Kontext, kostet also keine Antwort.
    pub fn note(&self, landed: &Landed) -> String {
        let mut out = self.changed("this chat", landed);
        if !landed.crew.is_empty() {
            out.push_str(&format!(" These workers came along and continue here, `deck-worker` works as before: {}. A `deck-worker wait` from before has ended; start it again in the background if you still need the result.", landed.crew.join(", ")));
        }
        let stay: Vec<String> = self.workers.iter().cloned().chain(landed.stay.iter().map(|s| format!("{} ({})", s.name, s.problem))).collect();
        if !stay.is_empty() {
            out.push_str(&format!(" These workers keep running on the laptop, you can neither see nor steer them from here: {}.", stay.join(", ")));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moving() -> (MoveIn, Vec<Placed>) {
        let m = MoveIn { local_root: r"C:\Users\Jörg\Repos".into(), repos_root: "/home/dev/repos".into(), workers: vec!["w1".into()], ..Default::default() };
        let api = Placed { from: r"C:\Users\Jörg\Repos\api".into(), to: "/home/dev/repos/wt/api-moved".into(), branch: "main".into(), dirty: true, ..Default::default() };
        let lost = Placed { from: r"C:\Users\Jörg\Repos\ui".into(), problem: "taken".into(), ..Default::default() };
        (m, vec![api, lost])
    }

    #[test]
    fn a_folder_finds_its_place_even_when_its_checkout_had_to_go_elsewhere() {
        let (m, placed) = moving();
        let there = |p: &str| m.there(p, &placed);
        assert_eq!(there(r"c:\users\jörg\repos\API\src\a").as_deref(), Some("/home/dev/repos/wt/api-moved/src/a"));
        assert_eq!(there("C:/Users/Jörg/Repos/").as_deref(), Some("/home/dev/repos"));
        assert_eq!(there(r"C:\Users\Jörg\Repos\api2").as_deref(), Some("/home/dev/repos/api2"), "kein halber Name");
        assert_eq!(there(r"C:\Users\Jörg"), None);
        assert_eq!(relative(r"C:\Users\Jörg\Repos\wt\1-ui", &m.local_root), "wt/1-ui");
        assert_eq!(relative(r"D:\sonst\tool", &m.local_root), "tool");
    }

    #[test]
    fn only_the_folder_of_each_line_changes_never_what_was_said() {
        let (m, placed) = moving();
        let said = r#"{"cwd":"C:\\Users\\Jörg\\Repos\\api","text":"steht da \"cwd\":\"C:\\Users\" und so"}"#;
        let log = format!("{said}\n{{\"cwd\":\"C:\\\\Windows\"}}\n{{\"cwd\":\"/schon/da\"}}\n{{\"cwd\":7}}\n");
        let new = m.log_there(&log, "/home/dev/repos", &placed);
        let lines: Vec<Value> = new.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        assert_eq!(lines.iter().map(|l| l["cwd"].clone()).collect::<Vec<_>>(), ["/home/dev/repos/wt/api-moved".into(), "/home/dev/repos".into(), "/schon/da".into(), Value::from(7)]);
        assert_eq!(lines[0]["text"], "steht da \"cwd\":\"C:\\Users\" und so");
        assert!(new.ends_with('\n'));
    }

    #[test]
    fn no_login_travels_in_an_address_and_https_and_ssh_name_the_same_repo() {
        assert_eq!(without_login("https://x:geheim@github.com/a/b.git"), "https://github.com/a/b.git");
        assert_eq!(without_login("git@github.com:a/b.git"), "git@github.com:a/b.git");
        assert!(same_origin("https://github.com/A/b.git", "git@github.com:a/b"));
        assert!(same_origin("ssh://git@github.com/a/b", "https://github.com/a/b/"));
        assert!(!same_origin("https://github.com/a/b", "https://github.com/a/c"));
    }

    #[test]
    fn the_note_names_new_places_and_what_stayed_behind() {
        let (m, placed) = moving();
        let stay = vec![Stay { name: "w3".into(), problem: "no folder".into() }];
        let n = m.note(&Landed { cwd: "/home/dev/repos".into(), placed, crew: vec!["w2".into()], stay });
        assert!(n.contains("api -> /home/dev/repos/wt/api-moved (branch main, with the uncommitted changes)"), "{n}");
        assert!(n.contains("did NOT arrive (taken)") && n.contains("from here: w1, w3 (no folder).") && n.contains("as before: w2."), "{n}");
    }
}
