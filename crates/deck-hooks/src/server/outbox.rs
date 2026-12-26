//! Arbeit, die nur auf dem Server liegt, für den Laptop bereitlegen: je Branch ein Ref unter
//! `refs/agent-deck/out` (`deck_core::remote::sync::ask::OUT`), dazu `<branch>+open` mit dem
//! nicht Committeten. Der Laptop holt sie mit `git fetch`. Was es bei origin gibt oder was
//! der Laptop selbst herbrachte, zählt nicht.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use deck_core::remote::sync::ask::{OPEN, OUT};
use deck_core::remote::sync::hash;

use super::moving::{BROUGHT, BROUGHT_OPEN, Git};

/// Mehr nicht Committetes reist nicht (Daten, Modelle).
const OPEN_MAX: u64 = 200 * 1024 * 1024;

fn repos(root: &Path) -> Vec<(String, PathBuf)> {
    let all = fs::read_dir(root).into_iter().flatten().flatten();
    let mut out: Vec<_> = all.filter(|e| e.path().join(".git").is_dir()).map(|e| (e.file_name().to_string_lossy().into_owned(), e.path())).collect();
    out.sort();
    out
}

/// Gibt es seit `since` nicht Committetes, das klein genug ist?
fn worth_taking(g: &Git, dir: &Path, since: f64) -> bool {
    let Ok(all) = g.run(&["status", "--porcelain", "-z", "-uall", "--no-renames"]) else { return false };
    let (mut size, mut newest) = (0, 0.0_f64);
    for f in all.split('\0').filter_map(|l| l.get(3..)) {
        match fs::symlink_metadata(dir.join(f)) {
            Ok(m) => {
                size += m.len();
                newest = newest.max(m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0.0, |d| d.as_secs_f64()));
            }
            // Gelöscht: wann, sagt nur der Ordner.
            Err(_) => newest = newest.max(since),
        }
    }
    !all.is_empty() && newest >= since && size <= OPEN_MAX
}

/// (Branch, Ordner) je Checkout; ohne Branch zählt der Name des Ordners.
fn checkouts(g: &Git) -> Vec<(String, PathBuf)> {
    let text = g.run(&["worktree", "list", "--porcelain"]).unwrap_or_default();
    let of = |block: &str| {
        let line = |k: &str| block.lines().find_map(|l| l.strip_prefix(k));
        let dir = PathBuf::from(line("worktree ")?);
        let name = line("branch refs/heads/").map(String::from).or_else(|| Some(dir.file_name()?.to_string_lossy().into_owned()))?;
        dir.is_dir().then_some((name, dir))
    };
    text.split("\n\n").filter_map(of).collect()
}

/// Die Refs, die es geben soll: Name unter [`OUT`] → Commit.
fn wanted(g: &Git, since: f64) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let heads = g.run(&["for-each-ref", "refs/heads", "--format=%(objectname) %(committerdate:unix) %(refname:lstrip=2)"]).unwrap_or_default();
    for l in heads.lines() {
        let mut p = l.splitn(3, ' ');
        let (Some(sha), Some(at), Some(name)) = (p.next(), p.next().and_then(|t| t.parse::<f64>().ok()), p.next()) else { continue };
        if at >= since && g.run(&["rev-list", "-n", "1", sha, "--not", "--remotes=origin", &format!("--glob={BROUGHT}")]).is_ok_and(|r| !r.is_empty()) {
            out.insert(name.to_string(), sha.to_string());
        }
    }
    for (name, dir) in checkouts(g) {
        let here = Git::at(&dir);
        if !worth_taking(&here, &dir, since) {
            continue;
        }
        let (Ok(tree), Ok(head)) = (here.files(), here.run(&["rev-parse", "HEAD"])) else { continue };
        let same = |r: &str| here.run(&["rev-parse", "-q", "--verify", &format!("{r}^{{tree}}")]).as_deref() == Ok(&tree);
        if same(&format!("{BROUGHT_OPEN}/{name}")) {
            continue;
        }
        let name = format!("{name}{OPEN}");
        let old = format!("{OUT}/{name}");
        let kept = same(&old) && here.run(&["rev-parse", "-q", "--verify", &format!("{old}^1")]).as_deref() == Ok(&head);
        let commit = if kept { here.run(&["rev-parse", &old]) } else { here.run(&["-c", "user.name=Agent Deck", "-c", "user.email=agent-deck@localhost", "commit-tree", &tree, "-p", &head, "-m", "Agent Deck: open changes on the server"]) };
        if let Ok(c) = commit {
            out.insert(name, c);
        }
    }
    out
}

/// Refs nachführen; Repo → Stand, nur wo es etwas zu holen gibt.
pub fn collect(root: &Path, since: f64) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for (name, dir) in repos(root) {
        let g = Git::at(&dir);
        let new = wanted(&g, since);
        let old: BTreeMap<String, String> = g.run(&["for-each-ref", OUT, "--format=%(refname) %(objectname)"]).unwrap_or_default().lines().filter_map(|l| l.split_once(' ')).filter_map(|(r, s)| Some((r.strip_prefix(OUT)?.strip_prefix('/')?.to_string(), s.to_string()))).collect();
        // Erst weg, dann hin: `a` und `a/b` gibt es nie zugleich.
        for r in old.keys().filter(|r| !new.contains_key(*r)) {
            let _ = g.run(&["update-ref", "-d", &format!("{OUT}/{r}")]);
        }
        for (r, sha) in new.iter().filter(|(r, s)| old.get(*r) != Some(s)) {
            let _ = g.run(&["update-ref", &format!("{OUT}/{r}"), sha]);
        }
        if !new.is_empty() {
            out.insert(name, hash(format!("{new:?}").as_bytes()));
        }
    }
    out
}
