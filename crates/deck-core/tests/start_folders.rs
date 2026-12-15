//! Angeheftete Ordner und die Repos unter dem Repos-Ordner (`start_folders.rs`): was das
//! Menü der ＋-Karte zum Starten anbietet.

use std::fs;

use deck_core::start_folders::{PINNED_FOLDERS, folder_name, pin, pinned, repos_in, same_folder, unpin};
use serde_json::{Map, Value, json};

fn settings(v: Value) -> Map<String, Value> {
    v.as_object().cloned().unwrap()
}

#[test]
fn pins_are_read_tolerantly_and_keep_their_order() {
    let s = settings(json!({PINNED_FOLDERS: ["C:\\Repos\\api", 3, "", "  ", "\\\\wsl.localhost\\Ubuntu\\home\\dev\\web"]}));
    assert_eq!(pinned(&s), ["C:\\Repos\\api", "\\\\wsl.localhost\\Ubuntu\\home\\dev\\web"]);
    assert!(pinned(&settings(json!({PINNED_FOLDERS: "C:\\x"}))).is_empty());
    assert!(pinned(&Map::new()).is_empty());
}

#[test]
fn pinning_appends_once_and_unpinning_matches_the_folder_however_it_is_spelled() {
    let mut s = Map::new();
    assert!(pin(&mut s, "C:\\Repos\\api"));
    assert!(pin(&mut s, "C:\\Repos\\web"));
    assert!(!pin(&mut s, "c:/repos/API/"), "derselbe Ordner, anders geschrieben");
    assert_eq!(pinned(&s), ["C:\\Repos\\api", "C:\\Repos\\web"]);
    assert!(unpin(&mut s, "c:\\repos\\api\\"));
    assert!(!unpin(&mut s, "C:\\Repos\\api"));
    assert_eq!(pinned(&s), ["C:\\Repos\\web"]);
    assert!(unpin(&mut s, "C:\\Repos\\web"));
    assert!(!s.contains_key(PINNED_FOLDERS), "die letzte Nadel nimmt den Schlüssel mit");
}

#[test]
fn pinning_a_blank_folder_does_nothing() {
    let mut s = Map::new();
    assert!(!pin(&mut s, "  "));
    assert!(s.is_empty());
}

#[test]
fn folders_compare_without_case_separator_or_trailing_slash() {
    assert!(same_folder("C:\\Repos\\Api\\", "c:/repos/api"));
    assert!(!same_folder("C:\\Repos\\api", "C:\\Repos\\api2"));
}

#[test]
fn a_folder_is_named_by_its_last_part_on_windows_and_linux() {
    assert_eq!(folder_name("C:\\Repos\\api\\"), "api");
    assert_eq!(folder_name("/home/dev/repos/web"), "web");
    assert_eq!(folder_name("\\\\wsl.localhost\\Ubuntu\\home\\dev\\web"), "web");
    assert_eq!(folder_name("C:\\"), "C:");
}

#[test]
fn the_repos_are_the_subfolders_with_git_sorted_by_name() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    for (name, git_dir) in [("web", true), ("Api", true), ("docs", false), ("wt", false)] {
        fs::create_dir_all(root.join(name)).unwrap();
        if git_dir {
            fs::create_dir_all(root.join(name).join(".git")).unwrap();
        }
    }
    // Ein worktree hat eine `.git`-Datei: auch das ist ein Repo.
    fs::write(root.join("wt").join(".git"), "gitdir: ../web/.git/worktrees/wt").unwrap();
    fs::write(root.join("file.txt"), "").unwrap();
    let names: Vec<String> = repos_in(root).iter().map(|p| folder_name(&p.to_string_lossy())).collect();
    assert_eq!(names, ["Api", "web", "wt"]);
    assert!(repos_in(&root.join("missing")).is_empty());
}
