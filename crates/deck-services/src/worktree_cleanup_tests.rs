//! Der Dienst gegen ein simuliertes git: wann ein worktree fällt und wann er bleibt.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use super::*;

const MAIN_TREE: &str = "1111111111111111111111111111111111111111";
const OTHER_TREE: &str = "2222222222222222222222222222222222222222";

/// Antworten je Befehl (die Argumente mit Leerzeichen verbunden); was fehlt, endet mit 0
/// und leerer Ausgabe. Merkt sich jeden Aufruf.
#[derive(Default)]
struct FakeGit {
    answers: Mutex<HashMap<String, (i32, String)>>,
    calls: Mutex<Vec<(Place, String, String)>>,
}

impl FakeGit {
    /// Ein sauberer, hochgeladener Branch, dessen Inhalt schon in `origin/main` steckt.
    fn merged() -> FakeGit {
        let g = FakeGit::default();
        g.set("symbolic-ref --quiet --short HEAD", 0, "ticket/demo-1\n");
        g.set("config --get branch.ticket/demo-1.remote", 0, "origin\n");
        g.set("rev-parse --path-format=absolute --git-common-dir", 0, "C:/r/api/.git\n");
        g.set("symbolic-ref refs/remotes/origin/HEAD", 0, "refs/remotes/origin/main\n");
        g.set("rev-parse origin/main^{tree}", 0, &format!("{MAIN_TREE}\n"));
        g.set("merge-tree --write-tree origin/main HEAD", 0, &format!("{MAIN_TREE}\n"));
        g
    }

    fn set(&self, cmd: &str, code: i32, out: &str) {
        self.answers.lock().unwrap().insert(cmd.into(), (code, out.into()));
    }

    fn removed(&self) -> Vec<(String, String)> {
        self.calls.lock().unwrap().iter().filter(|(_, _, c)| c.starts_with("worktree remove")).map(|(_, d, c)| (d.clone(), c.clone())).collect()
    }
}

impl GitCli for FakeGit {
    fn git(&self, place: &Place, dir: &str, args: &[&str]) -> Result<(i32, String), String> {
        let cmd = args.join(" ");
        self.calls.lock().unwrap().push((place.clone(), dir.into(), cmd.clone()));
        Ok(self.answers.lock().unwrap().get(&cmd).cloned().unwrap_or((0, String::new())))
    }
}

fn setup(git: FakeGit) -> (tempfile::TempDir, String, Arc<FakeGit>, WorktreeCleanup) {
    let tmp = tempfile::tempdir().unwrap();
    let wt = tmp.path().join("api.wt").join("demo-1");
    std::fs::create_dir_all(&wt).unwrap();
    let git = Arc::new(git);
    let svc = WorktreeCleanup::new(git.clone(), tmp.path());
    let path = wt.to_string_lossy().into_owned();
    svc.remember(&path, &Place::Windows, 1000.0);
    (tmp, path, git, svc)
}

const DUE: f64 = 1000.0 + deck_core::worktree_cleanup::FIRST_LOOK_S;

#[test]
fn a_clean_pushed_branch_whose_content_is_in_main_is_removed_from_its_repo() {
    let (_tmp, path, git, svc) = setup(FakeGit::merged());
    assert!(svc.sweep(DUE - 1.0).is_empty(), "nicht vor dem ersten Blick");
    assert_eq!(svc.sweep(DUE), vec![Swept::Removed { path: path.clone() }]);
    assert_eq!(git.removed(), vec![("C:/r/api".to_string(), format!("worktree remove {path}"))]);
    assert!(svc.tracked().is_empty());
    let calls: Vec<String> = git.calls.lock().unwrap().iter().map(|c| c.2.clone()).collect();
    assert!(calls.contains(&"fetch --quiet --prune origin".to_string()));
    assert!(!calls.iter().any(|c| c.contains("--force")), "nie mit Gewalt");
}

#[test]
fn uncommitted_or_new_files_keep_the_worktree() {
    let git = FakeGit::merged();
    git.set("status --porcelain", 0, "?? notiz.txt\n");
    let (_tmp, path, git, svc) = setup(git);
    assert_eq!(svc.sweep(DUE), vec![Swept::Kept { path, why: Keep::Uncommitted }]);
    assert!(git.removed().is_empty());
    assert_eq!(svc.tracked().len(), 1);
}

#[test]
fn a_branch_never_pushed_has_no_pull_request_and_stays() {
    let git = FakeGit::merged();
    git.set("config --get branch.ticket/demo-1.remote", 1, "");
    let (_tmp, path, git, svc) = setup(git);
    assert_eq!(svc.sweep(DUE), vec![Swept::Kept { path, why: Keep::NeverPushed }]);
    assert!(git.removed().is_empty());
}

#[test]
fn a_branch_with_more_than_main_has_stays_and_is_looked_at_later_without_repeating_the_log() {
    let git = FakeGit::merged();
    git.set("merge-tree --write-tree origin/main HEAD", 0, &format!("{OTHER_TREE}\n"));
    let (_tmp, path, git, svc) = setup(git);
    assert_eq!(svc.sweep(DUE), vec![Swept::Kept { path, why: Keep::NotMerged }]);
    let next = svc.tracked()[0].next_look;
    assert!(svc.sweep(next - 1.0).is_empty(), "Pause");
    assert!(svc.sweep(next).is_empty(), "derselbe Grund wird nicht noch einmal gemeldet");
    assert!(git.removed().is_empty());
}

#[test]
fn a_conflict_with_main_counts_as_not_merged() {
    let git = FakeGit::merged();
    git.set("merge-tree --write-tree origin/main HEAD", 1, &format!("{OTHER_TREE}\nCONFLICT"));
    let (_tmp, path, _git, svc) = setup(git);
    assert_eq!(svc.sweep(DUE), vec![Swept::Kept { path, why: Keep::NotMerged }]);
}

#[test]
fn an_unreachable_server_or_old_git_leaves_everything_as_it_is() {
    let git = FakeGit::merged();
    git.set("fetch --quiet --prune origin", 128, "");
    let (_tmp, path, git, svc) = setup(git);
    assert_eq!(svc.sweep(DUE), vec![Swept::Kept { path: path.clone(), why: Keep::Unknown }]);
    assert!(git.removed().is_empty());

    let old = FakeGit::merged();
    old.set("merge-tree --write-tree origin/main HEAD", 129, "usage: git merge-tree");
    let (_tmp2, path2, old, svc2) = setup(old);
    assert_eq!(svc2.sweep(DUE), vec![Swept::Kept { path: path2, why: Keep::Unknown }]);
    assert!(old.removed().is_empty());
}

#[test]
fn a_worktree_an_agent_works_in_again_is_not_touched() {
    let (_tmp, path, git, svc) = setup(FakeGit::merged());
    svc.set_live(vec![format!("{path}\\src")]);
    assert_eq!(svc.sweep(DUE), vec![Swept::Kept { path, why: Keep::InUse }]);
    assert!(git.calls.lock().unwrap().is_empty(), "nicht einmal git gefragt");
}

#[test]
fn a_vanished_folder_is_forgotten_and_the_list_survives_a_restart() {
    let (tmp, path, _git, svc) = setup(FakeGit::merged());
    let again = WorktreeCleanup::new(Arc::new(FakeGit::default()), tmp.path());
    assert_eq!(again.tracked().len(), 1, "steht in worktrees.json");
    std::fs::remove_dir_all(&path).unwrap();
    assert_eq!(svc.sweep(DUE), vec![Swept::Forgotten { path, why: "Ordner gibt es nicht mehr" }]);
}

#[test]
fn the_same_worktree_is_remembered_once() {
    let (_tmp, path, _git, svc) = setup(FakeGit::merged());
    svc.remember(&path.to_uppercase(), &Place::Windows, 2000.0);
    assert_eq!(svc.tracked().len(), 1);
}

#[test]
fn a_wsl_worktree_is_asked_about_in_its_distro_with_its_linux_path() {
    let tmp = tempfile::tempdir().unwrap();
    let git = Arc::new(FakeGit::merged());
    git.set("rev-parse --path-format=absolute --git-common-dir", 0, "/home/d/api/.git\n");
    let svc = WorktreeCleanup::new(git.clone(), tmp.path());
    // Den UNC-Pfad gibt es hier nicht; in WSL heißt das nichts.
    svc.remember("\\\\wsl.localhost\\U\\home\\d\\api.wt\\demo-1", &Place::Wsl { distro: "U".into(), dir: "/home/d/api.wt/demo-1".into() }, 1000.0);
    assert_eq!(svc.sweep(DUE).len(), 1);
    let calls = git.calls.lock().unwrap().clone();
    assert!(calls.iter().all(|(p, _, _)| matches!(p, Place::Wsl { distro, .. } if distro == "U")));
    assert_eq!(calls[0].1, "/home/d/api.wt/demo-1");
    assert_eq!(git.removed(), vec![("/home/d/api".to_string(), "worktree remove /home/d/api.wt/demo-1".to_string())]);
}

#[test]
fn a_worktree_on_the_server_is_asked_about_there_and_stays_while_somebody_works_in_it() {
    let tmp = tempfile::tempdir().unwrap();
    let git = Arc::new(FakeGit::merged());
    git.set("rev-parse --path-format=absolute --git-common-dir", 0, "/home/d/api/.git\n");
    let remove = "worktree remove /home/d/api.wt/demo-1";
    git.set(remove, deck_core::remote::launch::EXIT_BUSY, "");
    let svc = WorktreeCleanup::new(git.clone(), tmp.path());
    let place = Place::Server { host: "dev@box".into(), dir: "/home/d/api.wt/demo-1".into() };
    svc.remember("C:\\deck\\remote\\dev@box\\home\\d\\api.wt\\demo-1", &place, 1000.0);
    assert!(matches!(&svc.sweep(DUE)[..], [Swept::Kept { why: Keep::InUse, .. }]));
    assert!(git.calls.lock().unwrap().iter().all(|(p, _, _)| *p == place));

    git.set(remove, 0, "");
    let again = WorktreeCleanup::new(git.clone(), tmp.path());
    assert!(matches!(&again.sweep(DUE + 4000.0)[..], [Swept::Removed { .. }]), "auch nach einem Neustart des Decks");
}
