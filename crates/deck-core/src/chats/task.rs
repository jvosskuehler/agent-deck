//! Aufträge an die andere Seite: dort einen Arbeiter ohne Fenster starten, ansehen, anschreiben,
//! stoppen (`deck-chat worker`).
//!
//! Was erlaubt ist, entscheidet der Rechner, auf dem gearbeitet wird ([`Grant`]), nie der
//! Absender: Ordner nur unter seinem Repos-Ordner, Rechte aus seinen eigenen Einstellungen,
//! keine claude-Argumente von außen, und nur Arbeiter, die von der anderen Seite kamen.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{Chat, Place};
use crate::agent_flags::{valid_effort, valid_model};
use crate::remote::sync::ask::inside;
use crate::worker::args::valid_name;

/// Länger wird keine Antwort; ein Ergebnis darüber gehört in eine Datei.
pub const MAX_REPLY: usize = 100_000;
pub const NO_FOLDER: &str = "WORKERS_NO_FOLDER: no repos folder is set in Agent Deck on the laptop, so there is no place to work. The user sets it in the settings of Agent Deck.";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum Do {
    Start {
        /// Unter dem Repos-Ordner der anderen Seite.
        cwd: String,
        prompt: String,
        #[serde(default)]
        model: Option<String>,
        #[serde(default)]
        effort: Option<String>,
    },
    List,
    /// Das Ergebnis, falls er fertig ist.
    Result,
    Send { text: String },
    Stop,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Task {
    pub id: String,
    /// Name ohne die Herkunft davor; leer bei `List`.
    #[serde(default)]
    pub name: String,
    #[serde(flatten)]
    pub what: Do,
    #[serde(default)]
    pub from: Option<Chat>,
    /// Herkunftsmarke des Fensters, für die Zahl auf seiner Kachel.
    #[serde(default)]
    pub shell: Option<String>,
    /// Wie bei einem Brief: fragt der Absender nicht nach Berechtigungen?
    #[serde(default)]
    pub bypass: Option<bool>,
    pub at: f64,
}

/// Was dabei herauskam: Exit-Code und Ausgabe wie bei `deck-worker`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub id: String,
    pub code: i32,
    pub text: String,
}

/// Was dieser Rechner der anderen Seite erlaubt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grant {
    /// Von wo die Aufträge kommen.
    pub from: Place,
    pub repos_root: PathBuf,
}

/// Der fertige Aufruf von `deck-worker`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    pub args: Vec<String>,
    /// Liegt als Datei bereit, `--prompt-file` steht noch nicht in `args`.
    pub prompt: Option<String>,
}

/// Arbeiter von `place` tragen ihre Herkunft im Namen: so sieht man sie auf beiden Seiten, und
/// mehr als diese kann die andere Seite nicht ansprechen.
pub fn real_name(place: Place, name: &str) -> Option<String> {
    let full = format!("{}-{name}", place.name());
    (!name.is_empty() && valid_name(&full)).then_some(full)
}

/// Der Name ohne Herkunft; `None` = kam nicht von `place`.
pub fn guest_name(place: Place, full: &str) -> Option<&str> {
    full.strip_prefix(place.name())?.strip_prefix('-').filter(|n| !n.is_empty())
}

/// Fest statt aus settings.json: dort steht, was zuletzt mit `/model` für einen Chat gewählt wurde.
pub const DEFAULT_MODEL: &str = "opus";

impl Grant {
    fn folder(&self, cwd: &str) -> Result<String, String> {
        let bad = |why: &str| format!("WORKER_FOLDER_REFUSED: {cwd} {why}. --cwd is a folder below the repos folder of the {}, e.g. wt/4500-api.", self.from.other().name());
        let rel = if cwd.trim() == "." { String::new() } else { inside(cwd).ok_or_else(|| bad("is not a path below it"))? };
        let real = |p: &Path| std::fs::canonicalize(p).ok().filter(|p| p.is_dir());
        // Auch eine Verknüpfung darunter darf nicht hinausführen.
        let (Some(root), Some(dir)) = (real(&self.repos_root), real(&self.repos_root.join(rel))) else { return Err(bad("does not exist there")) };
        if !dir.starts_with(&root) {
            return Err(bad("leads out of it"));
        }
        Ok(dir.to_string_lossy().trim_start_matches(r"\\?\").to_string())
    }

    pub fn call(&self, t: &Task) -> Result<Call, String> {
        let words = |w: &[&str]| w.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        if t.what == Do::List {
            return Ok(Call { args: words(&["list", "--json"]), prompt: None });
        }
        let name = real_name(self.from, &t.name).ok_or("WORKER_NAME_INVALID: a-z, 0-9, - and _, at most 30 characters.")?;
        let mut prompt = None;
        let args = match &t.what {
            Do::List => Vec::new(),
            Do::Result => words(&["wait", &name, "--timeout", "0"]),
            Do::Stop => words(&["stop", &name]),
            Do::Send { text } => {
                prompt = Some(text.clone());
                words(&["send", &name])
            }
            Do::Start { cwd, prompt: text, model, effort } => {
                let mut a = words(&["start", &name, "--cwd", &self.folder(cwd)?]);
                let model = model.as_deref().unwrap_or(DEFAULT_MODEL);
                a.extend(words(&["--model", valid_model(model).ok_or("WORKER_MODEL_INVALID")?]));
                if let Some(e) = effort {
                    a.extend(words(&["--effort", valid_effort(e).ok_or("WORKER_EFFORT_INVALID")?]));
                }
                // Sonst gelten die Einstellungen dieses Rechners. Mehr Rechte, als der Chat selbst
                // hat, bekommt er aber auch über einen Arbeiter nicht.
                if t.bypass != Some(true) {
                    a.extend(words(&["--permission-mode", "default"]));
                }
                let who = t.from.as_ref().map_or("a chat".into(), |c| format!("chat {} ({})", c.address(), c.title));
                prompt = Some(format!("[Agent Deck: this order comes from {who} on the {}. You work on the {}. Your final answer goes back there by itself.]\n\n{text}", self.from.name(), self.from.other().name()));
                a
            }
        };
        Ok(Call { args, prompt })
    }

    /// Die Antwort für die andere Seite; aus der Liste nur, was von dort kam.
    pub fn report(&self, t: &Task, code: i32, out: &str) -> Report {
        let text = match (&t.what, code) {
            (Do::List, 0) => self.list(out),
            (Do::Start { .. }, 0) => format!("Started {}.", t.name),
            _ => out.trim().chars().take(MAX_REPLY).collect(),
        };
        Report { id: t.id.clone(), code, text }
    }

    fn list(&self, json: &str) -> String {
        let all = serde_json::from_str::<Vec<Value>>(json.trim()).unwrap_or_default();
        let field = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
        let rows: Vec<String> = all
            .iter()
            .filter_map(|w| Some(format!("{}\t{}\t{}\t{}", guest_name(self.from, w.get("name")?.as_str()?)?, field(w, "phase"), field(w, "cwd"), field(w, "doing")).trim_end().to_string()))
            .collect();
        if rows.is_empty() { "No workers.".into() } else { rows.join("\n") }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grant() -> (tempfile::TempDir, Grant) {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("repos/wt/a")).unwrap();
        std::fs::create_dir_all(d.path().join("privat")).unwrap();
        let g = Grant { from: Place::Server, repos_root: d.path().join("repos") };
        (d, g)
    }

    fn task(name: &str, what: Do, bypass: Option<bool>) -> Task {
        let from = Chat { id: "s1".into(), slot: Some("B4".into()), title: "Schwarm".into(), busy: false };
        Task { id: "t1".into(), name: name.into(), what, from: Some(from), shell: None, bypass, at: 0.0 }
    }

    fn start(cwd: &str, model: Option<&str>) -> Do {
        Do::Start { cwd: cwd.into(), prompt: "tu was".into(), model: model.map(String::from), effort: None }
    }

    #[test]
    fn a_worker_only_starts_below_the_repos_folder() {
        let (d, g) = grant();
        let ok = g.call(&task("bau", start("wt/a", Some("opus[1m]")), Some(true))).unwrap();
        let dir = std::fs::canonicalize(d.path().join("repos/wt/a")).unwrap().to_string_lossy().trim_start_matches(r"\\?\").to_string();
        assert_eq!(ok.args, ["start", "server-bau", "--cwd", &dir, "--model", "opus[1m]"]);
        assert!(ok.prompt.unwrap().contains("chat B4 (Schwarm) on the server"));
        assert!(g.call(&task("bau", start(".", None), Some(true))).is_ok());
        for bad in ["../privat", "/etc", "C:/Users", "wt/../../privat", "gibt-es-nicht", ""] {
            assert!(g.call(&task("bau", start(bad, None), Some(true))).unwrap_err().starts_with("WORKER_FOLDER_REFUSED"), "{bad}");
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(d.path().join("privat"), d.path().join("repos/raus")).unwrap();
            assert!(g.call(&task("bau", start("raus", None), Some(true))).unwrap_err().contains("leads out"));
        }
    }

    #[test]
    fn a_worker_without_a_model_does_not_take_the_one_from_the_settings() {
        let (_d, g) = grant();
        let args = g.call(&task("bau", start("wt/a", None), Some(true))).unwrap().args;
        assert_eq!(args[args.len() - 2..], ["--model", "opus"]);
    }

    #[test]
    fn nobody_gets_more_rights_through_a_worker_than_he_has() {
        let (_d, g) = grant();
        for careful in [None, Some(false)] {
            assert!(g.call(&task("a", start("wt/a", None), careful)).unwrap().args.ends_with(&["--permission-mode".into(), "default".into()]));
        }
        assert!(!g.call(&task("a", start("wt/a", None), Some(true))).unwrap().args.contains(&"--permission-mode".to_string()));
        for bad in ["--settings", "x y", "a;b"] {
            assert!(g.call(&task("a", start("wt/a", Some(bad)), Some(true))).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_other_side_only_reaches_its_own_workers() {
        let (_d, g) = grant();
        assert_eq!(g.call(&task("bau", Do::Stop, None)).unwrap().args, ["stop", "server-bau"]);
        assert_eq!(g.call(&task("bau", Do::Send { text: "x".into() }, None)).unwrap(), Call { args: vec!["send".into(), "server-bau".into()], prompt: Some("x".into()) });
        for bad in ["", "../x", "--lost", "Bau", &"x".repeat(34)] {
            assert_eq!(g.call(&task(bad, Do::Stop, None)).is_err(), bad != "--lost", "{bad}");
        }
        let all = r#"[{"name":"server-bau","phase":"running","cwd":"C:\\r","doing":"Bash"},{"name":"eigener","phase":"running","cwd":"C:\\geheim"}]"#;
        let r = g.report(&task("", Do::List, None), 0, all);
        assert_eq!((r.code, r.text.as_str()), (0, "bau\trunning\tC:\\r\tBash"));
    }
}
