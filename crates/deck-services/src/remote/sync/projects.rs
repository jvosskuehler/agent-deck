//! Projekte zwischen Laptop und Server: welche Repos es gibt, einen Checkout auf Anfrage
//! hinschicken und Arbeit vom Server als `server/<branch>` holen. Am Arbeitsstand hier ändert
//! sich dabei nichts.

use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use deck_core::git_head::parse_gitdir;
use deck_core::remote::host::Host;
use deck_core::remote::moving::{Ask as KnownAsk, pack_name, same_origin, without_login};
use deck_core::remote::sync::PUT;
use deck_core::remote::sync::ask::{Ask, Bring, IN, Local, OUT, Repo, Want, inside};

use super::super::bundle::TarFile;
use super::super::hub::Hub;
use super::super::moving::{describe, git, pack};
use super::super::ssh::ssh_exe;
use super::files::Layout;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Unter wessen Namen git hier committet.
pub fn author() -> Option<(String, String)> {
    let of = |key: &str| git(&std::env::temp_dir(), None, &["config", "--global", "--get", key]).ok().filter(|v| !v.is_empty());
    Some((of("user.name")?, of("user.email")?))
}

fn below(dir: &Path) -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    all.sort();
    all
}

/// Die Haupt-Checkouts direkt unter dem Repos-Ordner, soweit sie ein origin haben.
pub fn repos(root: &Path) -> Vec<Repo> {
    let of = |p: PathBuf| {
        let origin = without_login(&git(&p, None, &["config", "--get", "remote.origin.url"]).ok()?);
        Some(Repo { path: p.file_name()?.to_str()?.to_string(), origin }).filter(|r| !r.origin.is_empty())
    };
    below(root).into_iter().filter(|p| p.join(".git").is_dir()).filter_map(of).collect()
}

/// Der Branch, ohne git zu starten: es können viele Checkouts sein.
fn branch(dir: &Path) -> Option<String> {
    let git = dir.join(".git");
    let git = if git.is_file() { parse_gitdir(&fs::read_to_string(&git).ok()?, dir)? } else { git };
    let head = fs::read_to_string(git.join("HEAD")).ok()?;
    Some(head.trim().strip_prefix("ref: refs/heads/").unwrap_or_default().to_string())
}

/// Alle Checkouts, auch die worktrees in einem Sammelordner.
pub fn checkouts(root: &Path) -> Vec<Local> {
    let of = |p: &Path, path: String| Some(Local { path, branch: branch(p)? });
    let name = |p: &Path| p.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let mut out = Vec::new();
    for d in below(root) {
        if d.join(".git").exists() {
            out.extend(of(&d, name(&d)));
        } else {
            out.extend(below(&d).iter().filter(|p| p.join(".git").exists()).filter_map(|p| of(p, format!("{}/{}", name(&d), name(p)))));
        }
    }
    out
}

fn checkout(hub: &Hub, l: &Layout, path: &str, b: &mut Bring) -> Result<Option<Vec<u8>>, String> {
    let top = inside(path).map(|p| Path::new(&l.local_root).join(p.replace('/', "\\"))).filter(|t| t.join(".git").exists());
    let top = top.ok_or_else(|| format!("There is no checkout {path} on the laptop."))?;
    let c = describe(&top, &l.local_root)?;
    let known = hub.known(&KnownAsk { repos_root: l.remote.repos_root.clone(), mains: vec![(c.main.clone(), c.origin.clone())] })?;
    let bytes = pack(&top, &c, known.first().map_or(&[], Vec::as_slice))?;
    b.checkout = Some(c);
    Ok(bytes)
}

/// Eine Frage vom Server beantworten; auch ein Fehler ist eine Antwort, sonst wartet der Chat.
pub fn answer(hub: &Hub, l: &Layout, ask: &Ask) -> Result<(), String> {
    let mut b = Bring { id: ask.id.clone(), repos_root: l.remote.repos_root.clone(), ..Bring::default() };
    let mut bytes = None;
    match &ask.want {
        Want::List => b.list = checkouts(Path::new(&l.local_root)),
        Want::Checkout { path } => match checkout(hub, l, path, &mut b) {
            Ok(p) => bytes = p,
            Err(e) => b.problem = e,
        },
    }
    let head = serde_json::to_vec(&b).map_err(|e| e.to_string())?;
    let mut files = vec![TarFile { path: PUT.into(), bytes: head, executable: false }];
    files.extend(bytes.map(|bytes| TarFile { path: pack_name(0), bytes, executable: false }));
    hub.bring(&files)
}

/// `ssh` für git: dasselbe Programm und dieselben Schalter wie sonst.
fn ssh_command(host: &Host) -> String {
    let mut args = host.ssh_args(false, true);
    args.truncate(args.len() - 2);
    format!("\"{}\" {}", ssh_exe().to_string_lossy().replace('\\', "/"), args.join(" "))
}

/// Repos, in denen noch Arbeit vom Server liegt.
pub fn fetched_before(root: &Path) -> Vec<String> {
    let there = |p: &PathBuf| fs::read_dir(p.join(".git").join(IN.replace('/', "\\"))).is_ok_and(|mut d| d.next().is_some());
    below(root).into_iter().filter(there).filter_map(|p| Some(p.file_name()?.to_str()?.to_string())).collect()
}

/// Arbeit aus `repo` holen, die nur der Server hat; was dort inzwischen erledigt ist, geht hier
/// weg. Liefert, wie viele Branches es jetzt sind; `None` = dieses Repo gibt es hier nicht.
pub fn fetch(hub: &Hub, l: &Layout, repo: &str) -> Result<Option<usize>, String> {
    let Some(dir) = inside(repo).map(|r| Path::new(&l.local_root).join(r)).filter(|d| d.join(".git").is_dir()) else { return Ok(None) };
    let there = format!("{}/{repo}", l.remote.repos_root);
    let host = &l.remote.host;
    let mine = git(&dir, None, &["config", "--get", "remote.origin.url"]).unwrap_or_default();
    let (_, theirs) = hub.git(&host.to_string(), &there, &["config", "--get", "remote.origin.url"], std::time::Duration::from_secs(60))?;
    if mine.is_empty() || !same_origin(&mine, theirs.trim()) {
        return Ok(None);
    }
    crate::guard::check("git aufrufen").map_err(|e| e.to_string())?;
    let mut c = Command::new("git");
    c.arg("-C").arg(&dir).args(["-c", "maintenance.auto=false", "-c", "gc.auto=0", "fetch", "-q", "--no-tags", "--prune", "--no-write-fetch-head"]);
    c.arg(format!("{}:{there}", host.dest)).arg(format!("+{OUT}/*:{IN}/*"));
    c.env("GIT_SSH_COMMAND", ssh_command(host)).env("GIT_SSH_VARIANT", "ssh").env("GIT_TERMINAL_PROMPT", "0");
    let out = c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).creation_flags(CREATE_NO_WINDOW).output().map_err(|e| format!("git nicht startbar: {}", e.kind()))?;
    if !out.status.success() {
        return Err(format!("git fetch: Exit {}", out.status.code().unwrap_or(-1)));
    }
    Ok(Some(git(&dir, None, &["for-each-ref", IN, "--format=x"])?.lines().count()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn git_uses_the_ssh_of_windows_with_the_port_but_without_the_name() {
        let c = ssh_command(&Host::parse("dev@box:2222").unwrap());
        assert!(c.starts_with('"') && c.contains("ssh.exe\" -T") && c.contains("BatchMode=yes") && c.ends_with("-p 2222"), "{c}");
    }
}
