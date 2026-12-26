//! Ein Chat zieht vom Laptop hierher um (`deck_core::remote::moving`):
//! `deck-server known` sagt, welche Commits es hier schon gibt, `deck-server receive` nimmt
//! das `tar` entgegen, stellt die Checkouts auf und legt das Gespräch an seinen Platz.
//!
//! Was hier schon liegt, bleibt unberührt: ein Ordner wird nur benutzt, wenn er sauber auf
//! demselben Branch steht und niemand darin arbeitet. Sonst kommt der Stand vom Laptop in
//! einen eigenen worktree daneben.

use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use deck_core::agent_flags::valid_session;
use deck_core::claude::session_copy::copy_tree;
use deck_core::claude::summarize::enc_cwd;
use deck_core::paths::{atomic_write, load_json, save_json};
use deck_core::remote::crew::{companion_name, log_name};
use deck_core::remote::is_plain_path;
use deck_core::remote::moving::{ANSWER, Ask, COMPANION, Checkout, FILE, Known, LOG, Landed, MoveIn, Placed, REF, pack_name, same_origin};
use deck_core::worker::args::Spec;
use deck_core::worktree_cleanup::in_use;
use serde_json::{Map, Value};

use super::{Dirs, workers};
use super::git::places;

/// Je Chat, was sein Umzug anlegte: Ordner → Stand seiner Dateien. Ein zweiter Anlauf darf
/// genau das ersetzen, solange es niemand angefasst hat.
const SEEN: &str = "seen.json";
const NOTE: &str = "note.md";
/// Was der Laptop herbrachte, je Branch: das gehört nicht zu dem, was er zurückholt (`outbox`).
pub(super) const BROUGHT: &str = "refs/agent-deck/in";
pub(super) const BROUGHT_OPEN: &str = "refs/agent-deck/in-open";
/// Aufträge der Arbeiter, die mitkamen, bis der Chat hier aufgeht.
const CREW: &str = "crew.json";
/// Mehr Commits braucht es nicht, um das Paket klein zu halten.
const KNOWN_MAX: &str = "--count=300";

pub(super) struct Git<'a> {
    dir: &'a Path,
    index: Option<PathBuf>,
}

impl Git<'_> {
    pub(super) fn at(dir: &Path) -> Git<'_> {
        Git { dir, index: None }
    }

    /// Die Ausgabe ohne Zeilenende, wenn git zufrieden war; sonst seine letzte Meldung.
    pub(super) fn run(&self, args: &[&str]) -> Result<String, String> {
        // Über die Login-Shell: ihr PATH kennt auch `git-lfs`. Hooks des Repos laufen nicht.
        let mut c = Command::new("bash");
        c.args(["-lc", r#"exec git "$@""#, "git", "-c", "core.hooksPath=/dev/null", "-C"]).arg(self.dir).args(args);
        c.env("GIT_TERMINAL_PROMPT", "0").env("GIT_OPTIONAL_LOCKS", "0").env_remove("GIT_DIR").env_remove("GIT_WORK_TREE").current_dir("/").stdin(Stdio::null());
        if let Some(i) = &self.index {
            c.env("GIT_INDEX_FILE", i);
        }
        let out = c.output().map_err(|e| e.to_string())?;
        if out.status.success() {
            return Ok(String::from_utf8_lossy(&out.stdout).trim_end().to_string());
        }
        let err = String::from_utf8_lossy(&out.stderr);
        Err(format!("git {}: {}", args.first().unwrap_or(&""), err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("?").trim()))
    }

    fn ok(&self, args: &[&str]) -> bool {
        self.run(args).is_ok()
    }

    /// Der Stand aller Dateien, die git nicht ignoriert, als Tree; am Index ändert sich nichts.
    pub(super) fn files(&self) -> Result<String, String> {
        let own = PathBuf::from(self.run(&["rev-parse", "--path-format=absolute", "--git-path", "index"])?);
        let index = own.with_extension(format!("deck-{}", std::process::id()));
        let _ = fs::copy(&own, &index);
        let g = Git { dir: self.dir, index: Some(index.clone()) };
        let tree = g.run(&["add", "-A"]).and_then(|_| g.run(&["write-tree"]));
        let _ = fs::remove_file(index);
        tree
    }
}

pub(super) fn origin(dir: &Path) -> String {
    Git::at(dir).run(&["config", "--get", "remote.origin.url"]).unwrap_or_default()
}

/// Steht hier selbst ein Checkout (nicht nur irgendwo darüber)?
pub(super) fn is_checkout(dir: &Path) -> bool {
    dir.join(".git").exists() && Git::at(dir).ok(&["rev-parse", "--git-dir"])
}

pub(super) fn free(dir: &Path) -> bool {
    fs::read_dir(dir).map_or_else(|e| e.kind() == io::ErrorKind::NotFound, |mut d| d.next().is_none())
}

fn answer(json: serde_json::Result<String>) -> i32 {
    println!("{ANSWER}{}", json.unwrap_or_default());
    0
}

pub fn known(input: impl Read) -> i32 {
    let Ok(ask) = serde_json::from_reader::<_, Ask>(input) else { return 2 };
    let of = |(main, from): &(String, String)| {
        let dir = Path::new(&ask.repos_root).join(main);
        if !is_checkout(&dir) || !same_origin(&origin(&dir), from) {
            return Vec::new();
        }
        let all = Git::at(&dir).run(&["for-each-ref", "--sort=-committerdate", KNOWN_MAX, "--format=%(objectname)", "refs/heads", "refs/remotes"]);
        all.unwrap_or_default().lines().map(String::from).collect()
    };
    answer(serde_json::to_string(&ask.mains.iter().map(of).collect::<Known>()))
}

struct Place<'a> {
    root: &'a Path,
    /// Ordner, in denen hier jemand arbeitet.
    busy: Vec<String>,
    seen: Map<String, Value>,
}

impl Place<'_> {
    fn in_use(&self, dir: &Path) -> bool {
        in_use(&dir.to_string_lossy(), &self.busy)
    }

    /// Alles hier stammt vom letzten Anlauf und ist seither unverändert?
    fn ours(&self, dir: &Path) -> bool {
        let tree = self.seen.get(&*dir.to_string_lossy()).and_then(Value::as_str);
        tree.is_some() && Git::at(dir).files().ok().as_deref() == tree
    }

    /// Den Ordner auf den Stand bringen, wenn dabei nichts verloren geht.
    fn reuse(&self, dir: &Path, c: &Checkout) -> bool {
        let g = Git::at(dir);
        if self.in_use(dir) {
            return false;
        }
        let clean = || g.run(&["status", "--porcelain"]).is_ok_and(|s| s.is_empty());
        let emptied = || self.ours(dir) && g.ok(&["reset", "-q", "--hard"]) && g.ok(&["clean", "-fdq"]);
        if !clean() && !emptied() {
            return false;
        }
        if c.branch.is_empty() {
            return g.run(&["rev-parse", "HEAD"]).as_deref() == Ok(&c.head);
        }
        g.run(&["symbolic-ref", "-q", "--short", "HEAD"]).as_deref() == Ok(&c.branch) && g.ok(&["merge-base", "--is-ancestor", "HEAD", &c.head]) && g.ok(&["merge", "-q", "--ff-only", &c.head])
    }

    /// Ein neuer worktree, auf dem Branch, wenn der hier frei ist und nichts Eigenes hat.
    fn add(&self, main: &Path, dir: &Path, c: &Checkout) -> Result<(), String> {
        let (g, to) = (Git::at(main), dir.to_string_lossy());
        let _ = g.run(&["worktree", "prune"]);
        dir.parent().map_or(Ok(()), fs::create_dir_all).map_err(|e| e.to_string())?;
        let branch = format!("refs/heads/{}", c.branch);
        if !c.branch.is_empty() {
            let there = g.ok(&["show-ref", "--verify", "-q", &branch]);
            if !there && g.ok(&["worktree", "add", "-q", "-b", &c.branch, &to, &c.head]) {
                return Ok(());
            }
            // `branch -f` weigert sich, wenn er irgendwo ausgecheckt ist.
            if there && g.ok(&["merge-base", "--is-ancestor", &branch, &c.head]) && g.ok(&["branch", "-f", &c.branch, &c.head]) && g.ok(&["worktree", "add", "-q", &to, &c.branch]) {
                return Ok(());
            }
        }
        g.run(&["worktree", "add", "-q", "--detach", &to, &c.head]).map(drop)
    }

    fn beside(&self, c: &Checkout) -> PathBuf {
        let name = c.path.rsplit('/').next().unwrap_or("repo");
        let wt = self.root.join("wt");
        let dirs = (1..).map(|n| wt.join(if n == 1 { format!("{name}-moved") } else { format!("{name}-moved-{n}") }));
        dirs.into_iter().find(|d| free(d) || is_checkout(d) && !self.in_use(d) && self.ours(d)).unwrap_or(wt)
    }

    fn checkout(&mut self, c: &Checkout, pack: &Path) -> Result<Placed, String> {
        let (dir, mut main) = (self.root.join(&c.path), self.root.join(&c.main));
        let mut fresh = false;
        if !is_checkout(&main) || !same_origin(&origin(&main), &c.origin) {
            // Unter dem Namen liegt hier etwas anderes: das Repo bekommt einen eigenen Platz.
            if !free(&main) {
                main = self.root.join("wt").join(format!("{}-repo-moved", c.main.rsplit('/').next().unwrap_or("repo")));
            }
            if !is_checkout(&main) {
                fs::create_dir_all(&main).map_err(|e| e.to_string())?;
                let g = Git::at(&main);
                g.run(&["init", "-q"])?;
                if !c.origin.is_empty() {
                    g.run(&["remote", "add", "origin", &c.origin])?;
                }
                fresh = true;
            }
        }
        let g = Git::at(&main);
        if pack.is_file() {
            g.run(&["fetch", "-q", "--no-tags", &pack.to_string_lossy(), &format!("+{REF}:{REF}")])?;
        }
        g.run(&["cat-file", "-e", &format!("{}^{{commit}}", c.head)])?;
        let mut why = "";
        let to = if fresh && c.main == c.path {
            let on: &[&str] = if c.branch.is_empty() { &["checkout", "-q", "--detach", &c.head] } else { &["checkout", "-q", "-B", &c.branch, &c.head] };
            g.run(on)?;
            main.clone()
        } else if free(&dir) {
            self.add(&main, &dir, c)?;
            dir
        } else if is_checkout(&dir) && same_origin(&origin(&dir), &c.origin) && self.reuse(&dir, c) {
            dir
        } else {
            why = "the folder of that name on the server is in use or holds other work and was left alone";
            let d = self.beside(c);
            if !free(&d) {
                g.run(&["worktree", "remove", "--force", &d.to_string_lossy()])?;
            }
            self.add(&main, &d, c)?;
            d
        };
        let here = Git::at(&to);
        if !c.work.is_empty() {
            here.run(&["read-tree", "-m", "-u", "HEAD", &c.work])?;
            here.run(&["reset", "-q"])?;
        }
        let name = if c.branch.is_empty() { to.file_name().unwrap_or_default().to_string_lossy().into_owned() } else { c.branch.clone() };
        let _ = g.run(&["update-ref", &format!("{BROUGHT}/{name}"), &c.head]);
        if !c.work.is_empty() {
            let _ = g.run(&["update-ref", &format!("{BROUGHT_OPEN}/{name}"), &c.work]);
        }
        let _ = g.run(&["update-ref", "-d", REF]);
        self.seen.insert(to.to_string_lossy().into_owned(), here.files()?.into());
        let branch = here.run(&["symbolic-ref", "-q", "--short", "HEAD"]).unwrap_or_default();
        if branch != c.branch && why.is_empty() {
            why = "the branch of that name is checked out elsewhere or has other commits on the server";
        }
        Ok(Placed { from: c.from.clone(), to: to.to_string_lossy().into_owned(), branch, dirty: !c.work.is_empty(), problem: why.into() })
    }
}

/// Ein einzelner Checkout, ohne Chat (`deck-laptop checkout`). `seen` wie bei [`SEEN`].
pub(super) fn place(dirs: &Dirs, root: &str, seen: Map<String, Value>, c: &Checkout, pack: &Path) -> Result<(Placed, Map<String, Value>), String> {
    let plain = |p: &str| is_plain_path(&format!("/{p}"));
    if !is_plain_path(root) || !plain(&c.path) || !plain(&c.main) {
        return Err("REMOTE_MOVE_UNREADABLE".into());
    }
    let mut p = Place { root: Path::new(root), busy: places(dirs), seen };
    let placed = p.checkout(c, pack)?;
    Ok((placed, p.seen))
}

fn moved_dir(dirs: &Dirs, session: &str) -> PathBuf {
    dirs.base().join("moved").join(session)
}

/// Der Hinweis für `claude`, wenn diese Session vom Laptop kam.
pub fn note_of(dirs: &Dirs, session: &str) -> Option<Vec<u8>> {
    valid_session(session).then(|| fs::read(moved_dir(dirs, session).join(NOTE)).ok())?
}

/// Die Arbeiter, die mit diesem Chat kamen; nur einmal, danach führen sie sich selbst.
pub fn take_crew(dirs: &Dirs, session: &str) -> Vec<Spec> {
    let file = moved_dir(dirs, session).join(CREW);
    let crew = valid_session(session).then(|| load_json(&file)).flatten().and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
    if fs::remove_file(&file).is_err() { Vec::new() } else { crew }
}

/// Ein Gespräch im `tar` und wohin es gehört.
struct Log<'a> {
    session: &'a str,
    cwd: &'a str,
    file: PathBuf,
    companion: PathBuf,
}

/// Ein Gespräch an seinen Platz. Liegt dort eins, das hier weiterging, bleibt es daneben.
fn put_log(dirs: &Dirs, m: &MoveIn, placed: &[Placed], l: &Log) -> io::Result<()> {
    let log = m.log_there(&fs::read_to_string(&l.file)?, l.cwd, placed);
    let dir = dirs.home.join(".claude").join("projects").join(enc_cwd(l.cwd));
    fs::create_dir_all(&dir)?;
    let file = dir.join(format!("{}.jsonl", l.session));
    if fs::read(&file).is_ok_and(|old| !log.as_bytes().starts_with(&old)) {
        fs::rename(&file, dir.join(format!("{}.jsonl.before-agent-deck", l.session)))?;
    }
    atomic_write(&file, log.as_bytes())?;
    let c = copy_tree(&l.companion, &dir.join(l.session));
    if c.failed > 0 {
        eprintln!("REMOTE_MOVE_COMPANION_INCOMPLETE: {}", c.failed);
    }
    Ok(())
}

/// Gespräche der Arbeiter ablegen und festhalten, wer hier weitermacht.
fn take_in_crew(dirs: &Dirs, m: &MoveIn, landed: &mut Landed, from: &Path) -> io::Result<Vec<Spec>> {
    let (mut crew, stay) = m.crew_there(&landed.placed, |p| Path::new(p).exists(), |n| workers::runs(dirs, n));
    for s in &mut crew {
        let at = m.crew.iter().position(|o| o.name == s.name).unwrap_or(0);
        if let Some(session) = &s.resume {
            put_log(dirs, m, &landed.placed, &Log { session, cwd: &s.cwd, file: from.join(log_name(at)), companion: from.join(companion_name(at)) })?;
        }
        s.news = Some(m.worker_news(landed, &s.cwd));
    }
    landed.crew = crew.iter().map(|s| s.name.clone()).collect();
    landed.stay = stay;
    Ok(crew)
}

fn take_in(dirs: &Dirs, from: &Path) -> Result<Landed, String> {
    let m: MoveIn = load_json(&from.join(FILE)).and_then(|v| serde_json::from_value(v).ok()).ok_or("REMOTE_MOVE_UNREADABLE")?;
    let plain = |p: &str| is_plain_path(&format!("/{p}"));
    if !m.crew.iter().filter_map(|s| s.resume.as_deref()).all(valid_session) || !valid_session(&m.session) || !is_plain_path(&m.repos_root) || !m.checkouts.iter().all(|c| plain(&c.path) && plain(&c.main)) {
        return Err("REMOTE_MOVE_UNREADABLE".into());
    }
    let own = moved_dir(dirs, &m.session);
    let seen = match load_json(&own.join(SEEN)) {
        Some(Value::Object(o)) => o,
        _ => Map::new(),
    };
    let mut p = Place { root: Path::new(&m.repos_root), busy: places(dirs), seen };
    let mut landed = Landed::default();
    for (i, c) in m.checkouts.iter().enumerate() {
        let placed = p.checkout(c, &from.join(pack_name(i))).unwrap_or_else(|problem| {
            eprintln!("REMOTE_MOVE_CHECKOUT_FAILED: {}: {problem}", c.path);
            Placed { from: c.from.clone(), problem, ..Default::default() }
        });
        landed.placed.push(placed);
    }
    landed.placed.extend(m.left.iter().cloned());
    landed.cwd = m.there(&m.start, &landed.placed).unwrap_or_else(|| m.repos_root.clone());
    let io = |e: io::Error| format!("REMOTE_MOVE_FAILED: {e}");
    let _ = fs::remove_file(own.join(CREW));
    let crew = take_in_crew(dirs, &m, &mut landed, from).map_err(io)?;
    fs::create_dir_all(&landed.cwd).map_err(io)?;
    fs::create_dir_all(&own).map_err(io)?;
    save_json(&own.join(SEEN), &Value::Object(p.seen)).map_err(io)?;
    atomic_write(&own.join(NOTE), m.note(&landed).as_bytes()).map_err(io)?;
    put_log(dirs, &m, &landed.placed, &Log { session: &m.session, cwd: &landed.cwd, file: from.join(LOG), companion: from.join(COMPANION) }).map_err(io)?;
    // Zuletzt: erst wenn alles liegt, darf der Chat sie starten.
    if !crew.is_empty() {
        save_json(&own.join(CREW), &serde_json::to_value(&crew).map_err(|e| e.to_string())?).map_err(io)?;
    }
    Ok(landed)
}

pub fn receive(dirs: &Dirs) -> i32 {
    let from = dirs.base().join("moved").join(format!("incoming-{}", std::process::id()));
    let unpacked = fs::create_dir_all(&from).is_ok() && Command::new("tar").args(["xf", "-", "-C"]).arg(&from).stdin(Stdio::inherit()).status().is_ok_and(|s| s.success());
    let done = if unpacked { take_in(dirs, &from) } else { Err("REMOTE_MOVE_UNREADABLE".into()) };
    let _ = fs::remove_dir_all(&from);
    match done {
        Ok(landed) => answer(serde_json::to_string(&landed)),
        Err(e) => {
            eprintln!("Agent Deck: {e}");
            1
        }
    }
}
