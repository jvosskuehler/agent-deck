//! Einen Chat einpacken (`remote::moving`) mit echtem git in Wegwerfordnern: was reist, und
//! dass hier alles bleibt, wie es war. Mit dem Server spricht nur der letzte Test, und nur
//! ausdrücklich:
//!
//! ```text
//! DECK_MOVE_HOST=… DECK_MOVE_ROOT=/home/…/probe DECK_MOVE_LOG=….jsonl DECK_MOVE_START=… DECK_MOVE_LINUX=<Ordner der Programme> \
//!   cargo test -p deck-services --test remote_moving -- --ignored --nocapture
//! ```

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use deck_core::remote::Remote;
use deck_core::worker::args::Spec;
use deck_core::remote::host::Host;
use deck_core::remote::moving::{ANSWER, Known, Landed, MoveIn, REF};
use deck_services::remote::bundle::PROGRAMS;
use deck_services::remote::hub::{Hub, HubPaths};
use deck_services::remote::moving::{Chat, Member, send};
use deck_services::remote::ssh::{Link, Output, Ssh, RealSsh};

const SID: &str = "00000000-0000-4000-8000-000000000001";

#[derive(Default)]
struct Far {
    known: Mutex<Known>,
    got: Mutex<Vec<u8>>,
}

impl Ssh for Far {
    fn run(&self, _: &Host, cmd: &str, stdin: &[u8], _: Duration) -> Result<Output, String> {
        let answer = if cmd.ends_with(" known") {
            serde_json::to_string(&*self.known.lock().unwrap()).unwrap()
        } else {
            *self.got.lock().unwrap() = stdin.to_vec();
            serde_json::to_string(&Landed { cwd: "/r/tool".into(), ..Landed::default() }).unwrap()
        };
        Ok(Output { stdout: format!("{ANSWER}{answer}\n"), ..Default::default() })
    }
    fn open(&self, _: &Host, _: &str) -> Result<Link, String> {
        Err("zu".into())
    }
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git").arg("-C").arg(dir).args(["-c", "user.name=t", "-c", "user.email=t@example.org", "-c", "core.autocrlf=false"]).args(args).output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim_end().to_string()
}

fn hub(ssh: Arc<dyn Ssh>, dir: &Path, linux: PathBuf, host: &str, root: &str) -> (Hub, Remote) {
    let p = HubPaths { state_dir: dir.join("state"), linux_dir: linux, claude_dir: dir.join("claude"), app_dir: dir.join("app"), usage_dir: dir.join("usage") };
    let hub = Hub::new(ssh, p, Arc::new(|m| println!("{m}")));
    let remote = Remote { host: Host::parse(host).unwrap(), home: "/r".into(), repos_root: root.into(), mirror: dir.join("mirror").to_string_lossy().into_owned(), remote_control: false };
    hub.configure(Some(remote.clone()), "d1", false);
    (hub, remote)
}

/// Repos-Ordner mit dem Checkout `tool` und einem worktree davon.
fn repos(dir: &Path) -> PathBuf {
    let root = dir.join("Repos");
    let tool = root.join("tool");
    fs::create_dir_all(&tool).unwrap();
    git(&tool, &["init", "-q", "-b", "main"]);
    git(&tool, &["remote", "add", "origin", "https://ich:geheim@example.org/a/tool.git"]);
    fs::write(tool.join("a.txt"), "eins\n").unwrap();
    fs::write(tool.join(".gitignore"), ".env\n").unwrap();
    git(&tool, &["add", "-A"]);
    git(&tool, &["commit", "-qm", "eins"]);
    git(&tool, &["worktree", "add", "-q", "-b", "fix/x", "../wt/1-tool"]);
    root
}

fn unpack(far: &Far, to: &Path) -> MoveIn {
    let _ = fs::remove_dir_all(to);
    fs::create_dir_all(to).unwrap();
    fs::write(to.join("alles.tar"), &*far.got.lock().unwrap()).unwrap();
    assert!(Command::new("tar").args(["-xf", "alles.tar"]).current_dir(to).status().unwrap().success());
    serde_json::from_slice(&fs::read(to.join("move.json")).unwrap()).unwrap()
}

#[test]
fn open_changes_travel_and_nothing_here_moves() {
    let dir = tempfile::tempdir().unwrap();
    let root = repos(dir.path());
    let linux = dir.path().join("linux");
    fs::create_dir_all(&linux).unwrap();
    PROGRAMS.iter().for_each(|p| fs::write(linux.join(p), p).unwrap());
    let far = Arc::new(Far::default());
    let (hub, _) = hub(far.clone(), dir.path(), linux, "box", "/r");

    let wt = root.join("wt").join("1-tool");
    fs::write(wt.join("a.txt"), "zwei\n").unwrap();
    fs::write(wt.join("neu.txt"), "neu\n").unwrap();
    fs::write(wt.join(".env"), "geheim\n").unwrap();
    fs::write(wt.join("vorgemerkt.txt"), "v\n").unwrap();
    git(&wt, &["add", "vorgemerkt.txt"]);
    let before = git(&wt, &["status", "--porcelain"]);
    let refs = git(&wt, &["for-each-ref"]);

    let log = dir.path().join(format!("{SID}.jsonl"));
    fs::write(&log, "{}\n").unwrap();
    fs::create_dir_all(dir.path().join(SID).join("subagents")).unwrap();
    fs::write(dir.path().join(SID).join("subagents").join("u.jsonl"), "u").unwrap();
    let s = |p: &Path| p.to_string_lossy().into_owned();
    let crew_log = dir.path().join("arbeiter.jsonl");
    fs::write(&crew_log, "w\n").unwrap();
    fs::create_dir_all(dir.path().join("arbeiter")).unwrap();
    fs::write(dir.path().join("arbeiter").join("u.jsonl"), "u").unwrap();
    let member = |name: &str, transcript| Member { spec: Spec { name: name.into(), cwd: s(&wt), ..Spec::default() }, transcript };
    let crew = vec![member("w2", None), member("w3", Some(crew_log))];
    let chat = Chat { session: SID.into(), transcript: log, start: s(&root), dirs: vec![s(&wt.join("fehlt")), s(&dir.path().join("sonst"))], local_root: s(&root), repos_root: "/r".into(), workers: vec!["w1".into()], crew };

    *far.known.lock().unwrap() = vec![vec![]];
    send(&hub, &chat).unwrap();
    let out = dir.path().join("angekommen");
    let m = unpack(&far, &out);
    assert_eq!((m.checkouts.len(), m.left.len()), (1, 0), "der Repos-Ordner selbst ist kein Checkout: {m:?}");
    let c = &m.checkouts[0];
    assert_eq!((c.path.as_str(), c.main.as_str(), c.branch.as_str(), c.origin.as_str()), ("wt/1-tool", "tool", "fix/x", "https://example.org/a/tool.git"));
    assert!(out.join("companion/subagents/u.jsonl").is_file() && out.join("session.jsonl").is_file());
    assert_eq!(m.crew.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["w2", "w3"]);
    assert!(out.join("crew-1.jsonl").is_file() && out.join("crew-1/u.jsonl").is_file() && !out.join("crew-0.jsonl").exists());
    let there = dir.path().join("dort");
    fs::create_dir_all(&there).unwrap();
    git(&there, &["init", "-q"]);
    git(&there, &["fetch", "-q", &s(&out.join("0.pack")), &format!("{REF}:{REF}")]);
    assert_eq!(git(&there, &["ls-tree", "--name-only", &c.work]), ".gitignore\na.txt\nneu.txt\nvorgemerkt.txt");
    assert_eq!(git(&there, &["show", &format!("{}:a.txt", c.work)]), "zwei");
    assert_eq!(git(&there, &["rev-parse", &format!("{}^", c.work)]), c.head);

    assert_eq!((git(&wt, &["status", "--porcelain"]), git(&wt, &["for-each-ref"])), (before, refs));
    assert_eq!(git(&wt, &["diff", "--cached", "--name-only"]), "vorgemerkt.txt");

    // Hat der Server den Stand schon, reisen nur die Änderungen; ohne sie gar nichts.
    *far.known.lock().unwrap() = vec![vec![c.head.clone(), "1".repeat(40)]];
    send(&hub, &chat).unwrap();
    unpack(&far, &out);
    let heads = Command::new("git").arg("-C").arg(&wt).args(["bundle", "verify"]).arg(out.join("0.pack")).output().unwrap();
    assert!(String::from_utf8_lossy(&heads.stdout).contains(&c.head), "setzt den bekannten Stand voraus");
    git(&wt, &["reset", "-q", "--hard"]);
    git(&wt, &["clean", "-fdq"]);
    send(&hub, &chat).unwrap();
    assert!(unpack(&far, &out).checkouts[0].work.is_empty() && !out.join("0.pack").exists());
}

#[test]
#[ignore = "spricht mit einem echten Server"]
fn a_chat_really_arrives() {
    let env = |k: &str| std::env::var(k).unwrap_or_else(|_| panic!("{k} fehlt"));
    let dir = tempfile::tempdir().unwrap();
    let (hub, remote) = hub(Arc::new(RealSsh), dir.path(), env("DECK_MOVE_LINUX").into(), &env("DECK_MOVE_HOST"), &env("DECK_MOVE_ROOT"));
    hub.ensure_programs(&remote).unwrap();
    let log = PathBuf::from(env("DECK_MOVE_LOG"));
    let start = env("DECK_MOVE_START");
    let root = Path::new(&start).parent().unwrap().to_string_lossy().into_owned();
    // `DECK_MOVE_CREW` = `<spec.json>;<gespräch.jsonl>` eines Arbeiters, der stillhält.
    let crew = std::env::var("DECK_MOVE_CREW").into_iter().map(|c| {
        let (spec, log) = c.split_once(';').expect("spec;log");
        let spec: Spec = serde_json::from_slice(&fs::read(spec).unwrap()).unwrap();
        let log = PathBuf::from(log);
        Member { spec: Spec { resume: log.file_stem().map(|s| s.to_string_lossy().into_owned()), ..spec }, transcript: Some(log) }
    });
    let crew = crew.collect();
    let chat = Chat { session: log.file_stem().unwrap().to_string_lossy().into_owned(), transcript: log, start, dirs: vec![], local_root: root, repos_root: env("DECK_MOVE_ROOT"), workers: vec![], crew };
    println!("{:#?}\nstamp {}", send(&hub, &chat).unwrap(), hub.stamp().unwrap());
}
