//! `deck-server repos`: dieselben Repos wie auf dem Laptop, auf dem Stand von origin.
//! Fehlende werden geklont. Ein vorhandener Ordner rückt nur vor, wenn er sauber auf seinem
//! Standardbranch steht und niemand darin arbeitet; sonst kommen nur die Refs.

use std::fs;
use std::io::Read;
use std::path::Path;
use std::sync::Mutex;

use deck_core::remote::is_plain_path;
use deck_core::remote::moving::same_origin;
use deck_core::remote::sync::ANSWER;
use deck_core::remote::sync::ask::{Refreshed, Repo, Repos, inside};
use deck_core::worktree_cleanup::{default_branch, in_use};

use super::Dirs;
use super::git::places;
use super::moving::{Git, free, is_checkout, origin};

const AT_ONCE: usize = 4;

fn one(root: &Path, r: &Repo, busy: &[String]) -> Result<bool, String> {
    let dir = root.join(inside(&r.path).ok_or("path")?);
    if r.origin.is_empty() || r.origin.starts_with('-') {
        return Err("origin".into());
    }
    if free(&dir) {
        // Daneben und dann umbenennen: ein abgebrochener Klon sieht nie fertig aus.
        let part = root.join(format!(".{}.agent-deck", r.path.replace('/', "-")));
        let _ = fs::remove_dir_all(&part);
        let cloned = Git::at(root).run(&["clone", "-q", "--", &r.origin, &part.to_string_lossy()]);
        let done = cloned.and_then(|_| {
            let _ = fs::remove_dir(&dir);
            dir.parent().map_or(Ok(()), fs::create_dir_all).and_then(|()| fs::rename(&part, &dir)).map_err(|e| e.to_string())
        });
        let _ = fs::remove_dir_all(&part);
        return done.map(|()| true);
    }
    if !is_checkout(&dir) || !same_origin(&origin(&dir), &r.origin) {
        return Err("another folder of that name".into());
    }
    let g = Git::at(&dir);
    g.run(&["fetch", "-q", "--prune", "origin"])?;
    let main = g.run(&["symbolic-ref", "refs/remotes/origin/HEAD"]).ok().and_then(|r| default_branch(&r));
    if let Some(main) = main
        && g.run(&["symbolic-ref", "-q", "--short", "HEAD"]).is_ok_and(|b| main.strip_prefix("origin/") == Some(&b))
        && g.run(&["status", "--porcelain"]).is_ok_and(|s| s.is_empty())
        && !in_use(&dir.to_string_lossy(), busy)
    {
        // Eigene Commits hier: dann bleibt er stehen.
        let _ = g.run(&["merge", "-q", "--ff-only", &main]);
    }
    Ok(false)
}

/// Ohne Namen und E-Mail scheitert jeder Commit. Eigene des Servers bleiben.
fn sign(g: &Git, (name, email): &(String, String)) {
    for (key, value) in [("user.name", name), ("user.email", email)] {
        if g.run(&["config", "--global", "--get", key]).is_err() && !value.starts_with('-') {
            let _ = g.run(&["config", "--global", key, value]);
        }
    }
}

pub fn refresh(dirs: &Dirs, input: impl Read) -> i32 {
    let Ok(all) = serde_json::from_reader::<_, Repos>(input) else { return 2 };
    if !is_plain_path(&all.root) || fs::create_dir_all(&all.root).is_err() {
        return 2;
    }
    let (busy, root) = (places(dirs), Path::new(&all.root));
    if let Some(a) = &all.author {
        sign(&Git::at(root), a);
    }
    let (todo, done) = (Mutex::new(all.all.iter()), Mutex::new(Refreshed::default()));
    std::thread::scope(|s| {
        for _ in 0..AT_ONCE {
            s.spawn(|| {
                while let Some(r) = todo.lock().ok().and_then(|mut t| t.next()) {
                    let result = one(root, r, &busy);
                    let Ok(mut d) = done.lock() else { return };
                    match result {
                        Ok(true) => d.cloned.push(r.path.clone()),
                        Ok(false) => {}
                        Err(e) => d.failed.push((r.path.clone(), e)),
                    }
                }
            });
        }
    });
    println!("{ANSWER}{}", serde_json::to_string(&done.into_inner().unwrap_or_default()).unwrap_or_default());
    0
}
