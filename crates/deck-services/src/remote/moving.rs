//! Einen Chat vom Laptop auf den Server bringen (`deck_core::remote::moving`): die Checkouts,
//! in denen er arbeitet, mit Branch und nicht Committetem, und sein Gespräch. Hier wird nur
//! gelesen; am Arbeitsstand und am Index ändert sich nichts.

use std::fs;
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use deck_core::remote::crew::{companion_name, log_name};
use deck_core::remote::moving::{Ask, COMPANION, Checkout, FILE, LOG, Landed, MoveIn, Placed, REF, below, pack_name, relative, without_login};
use deck_core::worker::args::Spec;

use super::bundle::TarFile;
use super::hub::Hub;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const GIT_TIME: Duration = Duration::from_secs(600);
/// Eine Werkzeugausgabe darüber fehlt dem Chat nicht.
const COMPANION_FILE_MAX: u64 = 32 * 1024 * 1024;
const TOTAL_MAX: usize = 1024 * 1024 * 1024;

#[derive(Debug, Clone, Default)]
pub struct Chat {
    pub session: String,
    pub transcript: PathBuf,
    pub start: String,
    /// Weitere Ordner, in denen er arbeitet.
    pub dirs: Vec<String>,
    /// Der Repos-Ordner auf dem Laptop und auf dem Server.
    pub local_root: String,
    pub repos_root: String,
    /// Arbeiter, die hier weiterlaufen.
    pub workers: Vec<String>,
    /// Arbeiter, die mitkommen; sie halten still.
    pub crew: Vec<Member>,
}

#[derive(Debug, Clone, Default)]
pub struct Member {
    pub spec: Spec,
    /// Leer, wenn er noch gar nicht begann.
    pub transcript: Option<PathBuf>,
}

fn run(dir: &Path, index: Option<&Path>, args: &[&str]) -> Result<(i32, Vec<u8>), String> {
    crate::guard::check("git aufrufen").map_err(|e| e.to_string())?;
    let mut c = Command::new("git");
    c.arg("-C").arg(dir).args(["-c", "user.name=Agent Deck", "-c", "user.email=agent-deck@localhost"]).args(args);
    c.env("GIT_TERMINAL_PROMPT", "0").env("GIT_OPTIONAL_LOCKS", "0").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).creation_flags(CREATE_NO_WINDOW);
    if let Some(i) = index {
        c.env("GIT_INDEX_FILE", i);
    }
    let mut child = c.spawn().map_err(|e| format!("git nicht startbar: {}", e.kind()))?;
    let mut out = child.stdout.take().ok_or("git ohne Ausgabe")?;
    let reader = std::thread::spawn(move || {
        let mut b = Vec::new();
        let _ = out.read_to_end(&mut b);
        b
    });
    let until = Instant::now() + GIT_TIME;
    loop {
        match child.try_wait() {
            Ok(Some(s)) => return Ok((s.code().unwrap_or(1), reader.join().unwrap_or_default())),
            Ok(None) if Instant::now() < until => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("git {}: Zeitlimit", args.first().unwrap_or(&"")));
            }
        }
    }
}

pub(super) fn git(dir: &Path, index: Option<&Path>, args: &[&str]) -> Result<String, String> {
    match run(dir, index, args)? {
        (0, out) => Ok(String::from_utf8_lossy(&out).trim_end().to_string()),
        (code, _) => Err(format!("git {}: Exit {code}", args.first().unwrap_or(&""))),
    }
}

/// Der Checkout, in dem `dir` liegt. Einer, der den Repos-Ordner selbst umschließt, zählt nicht.
fn checkout_of(dir: &str, root: &str) -> Option<PathBuf> {
    let top = Path::new(dir).ancestors().find(|p| p.join(".git").exists())?;
    below(root, &top.to_string_lossy()).is_none().then(|| top.to_path_buf())
}

/// Was nicht committet ist, als Commit auf `head`; leer = nichts. Ohne Ignoriertes.
fn open_work(top: &Path, head: &str) -> Result<String, String> {
    if git(top, None, &["status", "--porcelain"])?.is_empty() {
        return Ok(String::new());
    }
    let own = PathBuf::from(git(top, None, &["rev-parse", "--path-format=absolute", "--git-path", "index"])?);
    let index = own.with_extension(format!("deck-{}", uuid::Uuid::new_v4().simple()));
    let _ = fs::copy(&own, &index);
    let tree = git(top, Some(&index), &["add", "-A"]).and_then(|_| git(top, Some(&index), &["write-tree"]));
    let _ = fs::remove_file(&index);
    git(top, None, &["commit-tree", &tree?, "-p", head, "-m", "Agent Deck: open changes"])
}

pub(super) fn describe(top: &Path, root: &str) -> Result<Checkout, String> {
    let from = top.to_string_lossy().into_owned();
    let head = git(top, None, &["rev-parse", "--verify", "HEAD"])?;
    let common = PathBuf::from(git(top, None, &["rev-parse", "--path-format=absolute", "--git-common-dir"])?);
    let path = relative(&from, root);
    // Ein bares Repo hat keinen Haupt-Checkout: dann steht der worktree für sich.
    let main = common.file_name().filter(|n| *n == ".git").and_then(|_| common.parent()).map_or_else(|| path.clone(), |m| relative(&m.to_string_lossy(), root));
    Ok(Checkout {
        branch: git(top, None, &["symbolic-ref", "-q", "--short", "HEAD"]).unwrap_or_default(),
        origin: without_login(&git(top, None, &["config", "--get", "remote.origin.url"]).unwrap_or_default()),
        work: open_work(top, &head)?,
        from,
        path,
        main,
        head,
    })
}

/// Die Commits, die der Server noch nicht hat; `None` = er hat alle.
pub(super) fn pack(top: &Path, c: &Checkout, known: &[String]) -> Result<Option<Vec<u8>>, String> {
    let tip = if c.work.is_empty() { &c.head } else { &c.work };
    let mut here = Vec::new();
    if !known.is_empty() {
        // Was der Server hat, dieser Rechner aber nicht kennt, sagt git hier nichts.
        let mut a = vec!["rev-list", "--ignore-missing", "--no-walk"];
        a.extend(known.iter().map(String::as_str));
        here.extend(git(top, None, &a)?.lines().map(|k| format!("^{k}")));
    }
    let mut count = vec!["rev-list", "--count", tip];
    count.extend(here.iter().map(String::as_str));
    if git(top, None, &count)? == "0" {
        return Ok(None);
    }
    git(top, None, &["update-ref", REF, tip])?;
    let mut a = vec!["bundle", "create", "-q", "-", REF];
    a.extend(here.iter().map(String::as_str));
    let out = run(top, None, &a);
    let _ = git(top, None, &["update-ref", "-d", REF]);
    match out? {
        (0, bytes) => Ok(Some(bytes)),
        (code, _) => Err(format!("git bundle: Exit {code}")),
    }
}

fn companion(dir: &Path, to: &str, out: &mut Vec<TarFile>) {
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(kind) = e.file_type() else { continue };
        let path = format!("{to}/{}", e.file_name().to_string_lossy());
        if kind.is_dir() {
            companion(&e.path(), &path, out);
        } else if kind.is_file()
            && e.metadata().is_ok_and(|m| m.len() <= COMPANION_FILE_MAX)
            && let Ok(bytes) = fs::read(e.path())
        {
            out.push(TarFile { path, bytes, executable: false });
        }
    }
}

fn log(from: &Path, path: String) -> Result<TarFile, String> {
    let bytes = fs::read(from).map_err(|e| format!("REMOTE_MOVE_LOG_UNREADABLE: {:?}", e.kind()))?;
    Ok(TarFile { path, bytes, executable: false })
}

/// Alles hinschicken und dort aufstellen. Wartet auf git und ssh, also nie unter der Sperre
/// des Decks. Ein Checkout, der sich nicht mitnehmen lässt, hält den Chat nicht auf: der
/// Hinweis dort nennt ihn.
pub fn send(hub: &Hub, chat: &Chat) -> Result<Landed, String> {
    let mut tops: Vec<PathBuf> = Vec::new();
    for d in std::iter::once(&chat.start).chain(&chat.dirs).chain(chat.crew.iter().map(|m| &m.spec.cwd)) {
        if let Some(t) = checkout_of(d, &chat.local_root)
            && !tops.iter().any(|o| deck_core::start_folders::same_folder(&o.to_string_lossy(), &t.to_string_lossy()))
        {
            tops.push(t);
        }
    }
    let mut left = Vec::new();
    let mut found = Vec::new();
    for top in tops {
        match describe(&top, &chat.local_root) {
            Ok(c) => found.push((top, c)),
            Err(problem) => left.push(Placed { from: top.to_string_lossy().into_owned(), problem, ..Default::default() }),
        }
    }
    let known = if found.is_empty() {
        Vec::new()
    } else {
        hub.known(&Ask { repos_root: chat.repos_root.clone(), mains: found.iter().map(|(_, c)| (c.main.clone(), c.origin.clone())).collect() })?
    };
    let none = Vec::new();
    let mut files = vec![log(&chat.transcript, LOG.into())?];
    let mut checkouts = Vec::new();
    for (i, (top, c)) in found.into_iter().enumerate() {
        match pack(&top, &c, known.get(i).unwrap_or(&none)) {
            Ok(bytes) => {
                files.extend(bytes.map(|bytes| TarFile { path: pack_name(checkouts.len()), bytes, executable: false }));
                checkouts.push(c);
            }
            Err(problem) => left.push(Placed { from: c.from, problem, ..Default::default() }),
        }
    }
    companion(&chat.transcript.with_extension(""), COMPANION, &mut files);
    for (i, t) in chat.crew.iter().enumerate().filter_map(|(i, m)| Some((i, m.transcript.as_ref()?))) {
        files.push(log(t, log_name(i))?);
        companion(&t.with_extension(""), &companion_name(i), &mut files);
    }
    let m = MoveIn { session: chat.session.clone(), start: chat.start.clone(), local_root: chat.local_root.clone(), repos_root: chat.repos_root.clone(), checkouts, left, workers: chat.workers.clone(), crew: chat.crew.iter().map(|m| m.spec.clone()).collect() };
    files.insert(0, TarFile { path: FILE.into(), bytes: serde_json::to_vec(&m).map_err(|e| e.to_string())?, executable: false });
    if files.iter().map(|f| f.bytes.len()).sum::<usize>() > TOTAL_MAX {
        return Err("REMOTE_MOVE_TOO_BIG".into());
    }
    hub.receive(&files)
}
