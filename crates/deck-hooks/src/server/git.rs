//! `deck-server git <GitCall>`: git für das Aufräumen der worktrees. Ein worktree, in dem
//! auf dem Server noch jemand arbeitet, wird nie entfernt, auch wenn das Deck nichts davon
//! weiß (ein zweiter Laptop, eine eigene Shell).

use std::path::Path;
use std::process::{Command, Stdio};

use deck_core::remote::is_plain_path;
use deck_core::remote::launch::{EXIT_BUSY, GitCall};
use deck_core::worktree_cleanup::in_use;

use super::{Dirs, session};

/// Arbeitsordner aller lesbaren Prozesse und alles, was die Sitzungen aller Decks melden.
pub fn places(dirs: &Dirs) -> Vec<String> {
    let procs = std::fs::read_dir("/proc").into_iter().flatten().flatten().filter_map(|e| std::fs::read_link(e.path().join("cwd")).ok());
    let mut out: Vec<String> = procs.map(|p| p.to_string_lossy().into_owned()).collect();
    for name in dirs.names("") {
        out.extend(session::places(dirs, &name));
    }
    out
}

pub fn git(dirs: &Dirs, call: &GitCall) -> i32 {
    if !is_plain_path(&call.dir) {
        return 2;
    }
    if let [a, b, .., path] = call.args.as_slice()
        && (a.as_str(), b.as_str()) == ("worktree", "remove")
    {
        // Auch hinter einer Verknüpfung: /proc nennt den echten Ordner.
        let real = Path::new(path).canonicalize().map_or_else(|_| path.clone(), |p| p.to_string_lossy().into_owned());
        let here = places(dirs);
        if in_use(path, &here) || in_use(&real, &here) {
            return EXIT_BUSY;
        }
    }
    // Die Login-Shell kennt den PATH des Nutzers, git braucht ihn für die Anmeldung (`gh`).
    let status = Command::new("bash")
        .args(["-lc", r#"exec git "$@""#, "git", "-C", &call.dir])
        .args(&call.args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .current_dir("/")
        .stdin(Stdio::null())
        .status();
    status.ok().and_then(|s| s.code()).unwrap_or(1)
}
