//! Die Regeln, nach denen das Deck seine eigenen Ticket-worktrees wieder abräumt.
//!
//! Nur worktrees, die ein Agent auf „Ticket zuweisen“ hin angelegt und in
//! `state\<slot>.worktree` gemeldet hat; das Deck merkt sie sich, wenn der Slot frei wird
//! (`worktrees.json`). Weg kommt einer erst, wenn alles zugleich gilt:
//! * kein lebender Agent arbeitet darin (Marker oder Arbeitsordner),
//! * nichts Uncommittetes, auch keine neuen Dateien,
//! * der Branch war auf dem Server (sonst gab es keinen PR),
//! * sein Inhalt steckt schon im Standardbranch des Servers: ein Zusammenführen ergäbe
//!   genau dessen Stand. Das erkennt Merge, Squash und Rebase gleich, ohne GitHub zu fragen.
//!
//! Bleibt eine Bedingung offen oder antwortet git nicht, bleibt der worktree stehen und
//! wird später wieder angesehen, mit wachsender Pause. Den Branch löscht das Deck nicht.
//! Die Abfragen selbst macht `deck_services::worktree_cleanup`.

use serde::{Deserialize, Serialize};

/// So lange nach dem Freiwerden wird ein worktree das erste Mal angesehen (s): Puffer für
/// einen Agenten, der im selben Ordner gleich wieder aufgeht (Absturz, Kontowechsel).
pub const FIRST_LOOK_S: f64 = 20.0;
/// Kürzeste und längste Pause zwischen zwei Blicken auf einen worktree, der bleibt (s).
pub const RETRY_MIN_S: f64 = 300.0;
pub const RETRY_MAX_S: f64 = 3600.0;
/// So lange (s) nach dem Freiwerden gibt das Deck einen worktree auf und vergisst ihn.
pub const FORGET_AFTER_S: f64 = 30.0 * 86_400.0;

/// Ein vom Deck angelegter worktree, den kein Agent mehr hat.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeckWorktree {
    /// Windows-Pfad (bei Agenten in WSL über `\\wsl.localhost\…`).
    pub path: String,
    /// WSL-Distro, in der git laufen muss; leer = Windows.
    #[serde(default)]
    pub distro: String,
    /// Server des Remote-Modus, auf dem git laufen muss; leer = dieser Rechner.
    #[serde(default)]
    pub server: String,
    /// Der Pfad, wie git ihn dort versteht (in WSL und auf dem Server der Linux-Pfad); leer = `path`.
    #[serde(default)]
    pub git_path: String,
    pub released_at: f64,
    #[serde(default)]
    pub next_look: f64,
    #[serde(default)]
    pub looks: u32,
    /// Grund, warum er beim letzten Blick blieb (fürs Protokoll nur bei Wechsel).
    #[serde(default)]
    pub kept_because: String,
}

/// Wo git für einen worktree läuft, mit seinem Linux-Pfad dort.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum Place {
    #[default]
    Windows,
    Wsl { distro: String, dir: String },
    Server { host: String, dir: String },
}

impl DeckWorktree {
    pub fn new(path: &str, place: &Place, now: f64) -> DeckWorktree {
        let (distro, server, git_path) = match place {
            Place::Windows => ("", "", ""),
            Place::Wsl { distro, dir } => (distro.as_str(), "", dir.as_str()),
            Place::Server { host, dir } => ("", host.as_str(), dir.as_str()),
        };
        DeckWorktree {
            path: path.to_string(),
            distro: distro.to_string(),
            server: server.to_string(),
            git_path: git_path.to_string(),
            released_at: now,
            next_look: now + FIRST_LOOK_S,
            looks: 0,
            kept_because: String::new(),
        }
    }

    pub fn place(&self) -> Place {
        let dir = self.git_path.clone();
        match (self.server.as_str(), self.distro.as_str()) {
            ("", "") => Place::Windows,
            ("", distro) => Place::Wsl { distro: distro.into(), dir },
            (host, _) => Place::Server { host: host.into(), dir },
        }
    }

    /// Wo git ihn findet.
    pub fn git_dir(&self) -> &str {
        if self.git_path.is_empty() { &self.path } else { &self.git_path }
    }

    /// Bleibt er: nächsten Blick verschieben, doppelt so weit wie zuletzt.
    pub fn postpone(&mut self, now: f64, why: Keep) {
        self.looks = self.looks.saturating_add(1);
        let pause = (RETRY_MIN_S * 2f64.powi(self.looks.min(8) as i32 - 1)).min(RETRY_MAX_S);
        self.next_look = now + pause;
        self.kept_because = why.as_str().to_string();
    }
}

/// Was beim Blick auf einen worktree herauskam.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keep {
    InUse,
    Uncommitted,
    Detached,
    NeverPushed,
    NotMerged,
    /// git antwortete nicht, Server nicht erreichbar, zu altes git.
    Unknown,
}

impl Keep {
    pub fn as_str(self) -> &'static str {
        match self {
            Keep::InUse => "ein Agent arbeitet darin",
            Keep::Uncommitted => "nicht committete Arbeit",
            Keep::Detached => "kein Branch ausgecheckt",
            Keep::NeverPushed => "Branch nie hochgeladen",
            Keep::NotMerged => "noch nicht im Standardbranch",
            Keep::Unknown => "git gab keine klare Antwort",
        }
    }
}

/// Ist `path` in Gebrauch: liegt ein Ordner eines lebenden Agenten darin oder ist er es?
/// Windows-Pfade, ohne Rücksicht auf Groß/klein und Schrägstrich.
pub fn in_use(path: &str, live_dirs: &[String]) -> bool {
    let me = norm(path);
    live_dirs.iter().map(|d| norm(d)).any(|d| d == me || d.starts_with(&format!("{me}/")))
}

fn norm(p: &str) -> String {
    p.trim().replace('\\', "/").trim_end_matches('/').to_lowercase()
}

/// Der Standardbranch des Servers aus `git symbolic-ref refs/remotes/origin/HEAD`
/// (`refs/remotes/origin/main` → `origin/main`).
pub fn default_branch(symbolic_ref: &str) -> Option<String> {
    let r = symbolic_ref.trim().strip_prefix("refs/remotes/")?;
    (r.starts_with("origin/") && r.len() > "origin/".len()).then(|| r.to_string())
}

/// Erste Zeile von `git merge-tree --write-tree`: der Baum des Ergebnisses.
pub fn merged_tree(merge_tree_out: &str) -> Option<&str> {
    let t = merge_tree_out.lines().next()?.trim();
    (t.len() >= 40 && t.chars().all(|c| c.is_ascii_hexdigit())).then_some(t)
}

/// Die Repo-Wurzel aus `git rev-parse --path-format=absolute --git-common-dir`
/// (`C:/r/api/.git` → `C:/r/api`). Ein Repo ohne `.git`-Ordner (bare) taugt nicht.
pub fn repo_root(common_dir: &str) -> Option<String> {
    let d = common_dir.trim().trim_end_matches(['/', '\\']);
    let root = d.strip_suffix("/.git").or_else(|| d.strip_suffix("\\.git"))?;
    (!root.is_empty()).then(|| root.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_worktree_is_in_use_when_an_agent_works_in_it_or_below() {
        let live = vec!["c:\\r\\api.wt\\demo-1\\src".to_string()];
        assert!(in_use("C:/r/api.wt/demo-1", &live));
        assert!(in_use("C:/r/api.wt/demo-1/", &["C:/R/API.WT/DEMO-1".into()]));
        assert!(!in_use("C:/r/api.wt/demo-12", &["C:/r/api.wt/demo-1".into()]));
        assert!(!in_use("C:/r/api.wt/demo-1", &["C:/r/api.wt/demo-12".into()]), "Nachbar mit gleichem Anfang zählt nicht");
    }

    #[test]
    fn a_kept_worktree_is_looked_at_less_and_less_often() {
        let mut w = DeckWorktree::new("C:/r/api.wt/demo-1", &Place::Windows, 1000.0);
        assert_eq!(w.next_look, 1000.0 + FIRST_LOOK_S);
        w.postpone(2000.0, Keep::NotMerged);
        assert_eq!(w.next_look, 2000.0 + RETRY_MIN_S);
        w.postpone(3000.0, Keep::NotMerged);
        assert_eq!(w.next_look, 3000.0 + 2.0 * RETRY_MIN_S);
        for _ in 0..10 {
            w.postpone(4000.0, Keep::Unknown);
        }
        assert_eq!(w.next_look, 4000.0 + RETRY_MAX_S);
        assert_eq!(w.kept_because, "git gab keine klare Antwort");
    }

    #[test]
    fn the_default_branch_comes_only_from_origin() {
        assert_eq!(default_branch("refs/remotes/origin/main\n").as_deref(), Some("origin/main"));
        assert_eq!(default_branch("refs/remotes/upstream/main"), None);
        assert_eq!(default_branch("refs/remotes/origin/"), None);
        assert_eq!(default_branch(""), None);
    }

    #[test]
    fn the_merge_result_is_the_first_line_and_must_be_a_tree_id() {
        let tree = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";
        assert_eq!(merged_tree(&format!("{tree}\n")), Some(tree));
        assert_eq!(merged_tree(&format!("{tree}\n100644 abc 1\tdatei\n\nCONFLICT")), Some(tree));
        assert_eq!(merged_tree("usage: git merge-tree"), None, "zu altes git");
        assert_eq!(merged_tree(""), None);
    }

    #[test]
    fn the_repo_root_is_the_folder_above_the_common_git_dir() {
        assert_eq!(repo_root("C:/r/api/.git\n").as_deref(), Some("C:/r/api"));
        assert_eq!(repo_root("/home/dev/repos/api/.git").as_deref(), Some("/home/dev/repos/api"));
        assert_eq!(repo_root("C:/r/api.git"), None, "bare");
    }

    #[test]
    fn a_ledger_from_an_older_deck_without_new_fields_still_reads() {
        let w: DeckWorktree = serde_json::from_str(r#"{"path":"C:/r/api.wt/demo-1","released_at":5.0}"#).unwrap();
        assert_eq!((w.distro.as_str(), w.next_look, w.looks), ("", 0.0, 0));
        assert_eq!(w.git_dir(), "C:/r/api.wt/demo-1");
        let l = DeckWorktree::new("\\\\wsl.localhost\\U\\home\\d\\api.wt\\x", &Place::Wsl { distro: "U".into(), dir: "/home/d/api.wt/x".into() }, 0.0);
        assert_eq!(l.git_dir(), "/home/d/api.wt/x");
    }
}
