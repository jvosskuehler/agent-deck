//! Ein Chat zieht vom Laptop auf den Server um: Checkouts, Gespräch, Hinweis.
#![cfg(unix)]

mod server_support;

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use deck_core::remote::moving::{ANSWER, Ask, Checkout, FILE, Known, LOG, Landed, MoveIn, NOTE, REF, pack_name};
use deck_core::worker::args::Spec;
use deck_core::worker::record::{Phase, WorkerRecord};
use serde_json::Value;
use server_support::*;

const SID: &str = "00000000-0000-4000-8000-000000000001";
const ORIGIN: &str = "https://example.org/a/tool.git";
const HERE: &str = r"C:\Users\x\Repos";

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git").arg("-C").arg(dir).args(["-c", "user.name=t", "-c", "user.email=t@example.org"]).args(args).output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim_end().to_string()
}

/// Das Repo auf dem Laptop, hier in einem eigenen Ordner, und der Server daneben.
struct Trip {
    b: Box_,
    laptop: PathBuf,
    path: String,
    main: String,
    crew: Vec<Spec>,
}

impl Trip {
    fn new(path: &str) -> Trip {
        let b = Box_::new();
        let laptop = b.home().join("laptop");
        fs::create_dir_all(&laptop).unwrap();
        git(&laptop, &["init", "-q", "-b", "main"]);
        for f in ["a.txt", "weg.txt"] {
            fs::write(laptop.join(f), "eins\n").unwrap();
        }
        git(&laptop, &["add", "-A"]);
        git(&laptop, &["commit", "-qm", "eins"]);
        Trip { b, laptop, path: path.into(), main: "tool".into(), crew: vec![] }
    }

    fn there(&self, p: &str) -> PathBuf {
        self.b.home().join("repos").join(p)
    }

    fn call(&self, what: &str, input: &[u8]) -> String {
        let mut c = self.b.server(&[what]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        c.stdin.take().unwrap().write_all(input).unwrap();
        let out = c.wait_with_output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        text.lines().find_map(|l| l.strip_prefix(ANSWER)).unwrap_or_else(|| panic!("{what}: {text}")).to_string()
    }

    fn known(&self) -> Vec<String> {
        let ask = Ask { repos_root: self.there("").to_string_lossy().trim_end_matches('/').into(), mains: vec![(self.main.clone(), ORIGIN.into())] };
        serde_json::from_str::<Known>(&self.call("known", serde_json::to_string(&ask).unwrap().as_bytes())).unwrap().remove(0)
    }

    /// Wie das Deck: alles festhalten, was der Server nicht hat, und hinschicken.
    fn go(&self, log: &str) -> Landed {
        let l = &self.laptop;
        let (head, branch) = (git(l, &["rev-parse", "HEAD"]), git(l, &["branch", "--show-current"]));
        let work = if git(l, &["status", "--porcelain"]).is_empty() {
            String::new()
        } else {
            git(l, &["add", "-A"]);
            let tree = git(l, &["write-tree"]);
            git(l, &["reset", "-q"]);
            git(l, &["commit-tree", &tree, "-p", &head, "-m", "offen"])
        };
        let tip = if work.is_empty() { &head } else { &work };
        git(l, &["update-ref", REF, tip]);
        let out = self.b.home().join("paket");
        let _ = fs::remove_dir_all(&out);
        fs::create_dir_all(out.join("companion/subagents")).unwrap();
        fs::write(out.join("companion/subagents/x.jsonl"), "x").unwrap();
        fs::write(out.join(LOG), log).unwrap();
        fs::write(out.join("crew-0.jsonl"), line("arbeiter")).unwrap();
        let known = self.known();
        if !known.contains(tip) {
            let not: Vec<String> = known.iter().filter(|k| Command::new("git").arg("-C").arg(l).args(["cat-file", "-e", k]).stderr(Stdio::null()).status().unwrap().success()).map(|k| format!("^{k}")).collect();
            let mut args = vec!["bundle", "create", "-q", "../paket/0.pack", REF];
            args.extend(not.iter().map(String::as_str));
            git(l, &args);
        }
        assert_eq!(pack_name(0), "0.pack");
        let c = Checkout { from: format!(r"{HERE}\{}", self.path.replace('/', "\\")), path: self.path.clone(), main: self.main.clone(), origin: ORIGIN.into(), branch, head, work };
        let m = MoveIn {
            session: SID.into(),
            start: c.from.clone(),
            local_root: HERE.into(),
            repos_root: self.b.home().join("repos").to_string_lossy().into(),
            checkouts: vec![c],
            crew: self.crew.clone(),
            ..Default::default()
        };
        fs::write(out.join(FILE), serde_json::to_string(&m).unwrap()).unwrap();
        let tar = Command::new("tar").args(["cf", "-", "-C"]).arg(&out).arg(".").output().unwrap().stdout;
        serde_json::from_str(&self.call("receive", &tar)).unwrap()
    }

    fn change(&self) {
        fs::write(self.laptop.join("a.txt"), "zwei\n").unwrap();
        fs::write(self.laptop.join("neu.txt"), "neu\n").unwrap();
        let _ = fs::remove_file(self.laptop.join("weg.txt"));
    }

    fn log_file(&self, cwd: &str) -> PathBuf {
        self.b.home().join(".claude/projects").join(deck_core::claude::summarize::enc_cwd(cwd)).join(format!("{SID}.jsonl"))
    }
}

fn status(dir: &Path) -> Vec<String> {
    git(dir, &["status", "--porcelain"]).lines().map(|l| l.trim().to_string()).collect()
}

fn line(text: &str) -> String {
    format!("{}\n", serde_json::json!({"cwd": format!(r"{HERE}\tool"), "text": text}))
}

#[test]
fn a_repo_the_server_does_not_have_arrives_with_branch_and_open_changes() {
    let t = Trip::new("tool");
    git(&t.laptop, &["checkout", "-qb", "feature/x"]);
    t.change();
    let landed = t.go(&line("hallo"));
    let dir = t.there("tool");
    assert_eq!(landed.cwd, dir.to_string_lossy());
    assert_eq!((landed.placed[0].branch.as_str(), landed.placed[0].problem.as_str(), landed.placed[0].dirty), ("feature/x", "", true));
    assert_eq!(status(&dir), ["M a.txt", "D weg.txt", "?? neu.txt"]);
    assert_eq!(git(&dir, &["config", "--get", "remote.origin.url"]), ORIGIN);
    assert!(git(&dir, &["for-each-ref", REF]).is_empty());
    // Damit der Laptop seine eigene Arbeit nicht zurückbekommt.
    assert_eq!(git(&dir, &["for-each-ref", "refs/agent-deck", "--format=%(refname:lstrip=2)"]).lines().count(), 2);

    let log = t.log_file(&landed.cwd);
    let v: Value = serde_json::from_str(fs::read_to_string(&log).unwrap().trim()).unwrap();
    assert_eq!((v["cwd"].as_str(), v["text"].as_str()), (Some(landed.cwd.as_str()), Some("hallo")));
    assert!(log.with_extension("").join("subagents/x.jsonl").is_file());
}

#[test]
fn a_second_try_replaces_only_what_the_first_one_brought() {
    let t = Trip::new("tool");
    t.change();
    let first = t.go(&line("1"));
    fs::write(t.laptop.join("a.txt"), "drei\n").unwrap();
    let second = t.go(&(line("1") + &line("2")));
    assert_eq!((second.cwd.as_str(), second.placed[0].problem.as_str()), (first.cwd.as_str(), ""));
    assert_eq!(fs::read_to_string(t.there("tool/a.txt")).unwrap(), "drei\n");
    assert_eq!(fs::read_to_string(t.log_file(&second.cwd)).unwrap().lines().count(), 2);

    // Jetzt arbeitet auf dem Server jemand damit weiter: nichts davon geht verloren.
    fs::write(t.there("tool/a.txt"), "vom server\n").unwrap();
    let third = t.go(&line("anders"));
    assert_eq!(fs::read_to_string(t.there("tool/a.txt")).unwrap(), "vom server\n");
    assert_eq!(third.cwd, t.there("wt/tool-moved").to_string_lossy());
    assert!(!third.placed[0].problem.is_empty() && third.placed[0].branch.is_empty(), "{third:?}");
    assert_eq!(fs::read_to_string(t.there("wt/tool-moved/a.txt")).unwrap(), "drei\n");
}

#[test]
fn a_worktree_lands_beside_the_checkout_the_server_already_has() {
    let t = Trip::new("wt/1-tool");
    let main = t.there("tool");
    git(&t.b.home(), &["clone", "-q", "laptop", "repos/tool"]);
    git(&main, &["remote", "set-url", "origin", "git@example.org:a/tool"]);
    fs::write(main.join("a.txt"), "eigene arbeit\n").unwrap();
    assert!(!t.known().is_empty());
    git(&t.laptop, &["checkout", "-qb", "fix/y"]);
    fs::write(t.laptop.join("b.txt"), "b\n").unwrap();
    git(&t.laptop, &["add", "-A"]);
    git(&t.laptop, &["commit", "-qm", "zwei"]);
    let landed = t.go(&line("x"));
    assert_eq!((landed.cwd.as_str(), landed.placed[0].branch.as_str()), (&*t.there("wt/1-tool").to_string_lossy(), "fix/y"));
    assert!(t.there("wt/1-tool/b.txt").is_file() && status(&t.there("wt/1-tool")).is_empty());
    assert_eq!(fs::read_to_string(main.join("a.txt")).unwrap(), "eigene arbeit\n");

    // Sauber und auf demselben Branch: der Ordner geht mit.
    fs::write(t.laptop.join("c.txt"), "c\n").unwrap();
    git(&t.laptop, &["add", "-A"]);
    git(&t.laptop, &["commit", "-qm", "drei"]);
    let again = t.go(&line("x"));
    assert_eq!((again.cwd, again.placed[0].problem.as_str()), (landed.cwd, ""));
    assert!(t.there("wt/1-tool/c.txt").is_file());
}

#[test]
fn another_repo_of_the_same_name_is_left_alone() {
    let t = Trip::new("tool");
    fs::create_dir_all(t.there("tool")).unwrap();
    fs::write(t.there("tool/fremd"), "x").unwrap();
    let landed = t.go(&line("x"));
    assert!(landed.cwd.contains("/repos/wt/tool-") && Path::new(&landed.cwd).join("a.txt").is_file(), "{landed:?}");
    assert_eq!(fs::read_dir(t.there("tool")).unwrap().count(), 1);
}

#[test]
fn claude_hears_of_the_move_when_the_chat_opens_there() {
    let t = Trip::new("tool");
    let landed = t.go(&line("x"));
    let spec = deck_core::remote::launch::ServerSpec { cwd: landed.cwd.clone(), ..t.b.spec("d1-A1-1", &["--resume", SID]) };
    let _win = t.b.attach(&spec);
    wait("läuft", || t.b.runs().len() == 1);
    assert!(t.b.runs()[0].windows(2).any(|a| a == ["--resume", SID]));
    let note = fs::read_to_string(t.b.home().join(".local/share/agent-deck/sessions/d1-A1-1").join(NOTE)).unwrap();
    assert!(note.contains(&format!("tool -> {}", landed.cwd)), "{note}");
}

/// Als Chat meldet er sich nur, als Arbeiter (`-p`) schreibt er seine Eingabe auf und ist fertig.
const CREW_CLAUDE: &str = r#"#!/bin/bash
if [ "$1" = auth ]; then echo '{"loggedIn": true, "loginExpiresAt": "2099-01-01T00:00:00Z"}'; exit 0; fi
printf '%s\n' "$PWD" "$@" "--" >> "$HOME/args.txt"
case " $* " in *" --remote-control "*) sleep 60; exit 0;; esac
echo '{"type":"system","subtype":"init","session_id":"00000000-0000-4000-8000-000000000007"}'
while read -r line; do echo "$line" >> "$HOME/eingabe"; echo '{"type":"result","subtype":"success","is_error":false,"result":"ok"}'; done
"#;

#[test]
fn workers_carry_on_in_their_session_as_soon_as_the_chat_opens_and_only_once() {
    use server_support::accounts::{account, as_account, server};
    let worker = "00000000-0000-4000-8000-000000000007";
    let mut t = Trip::new("tool");
    t.crew = vec![
        Spec { name: "w1".into(), cwd: format!(r"{HERE}\tool"), resume: Some(worker.into()), ..Spec::default() },
        Spec { name: "w2".into(), cwd: r"D:\woanders".into(), ..Spec::default() },
    ];
    let signed = server();
    for f in [".claude.json", ".claude/.credentials.json", ".claude/settings.json"] {
        fs::create_dir_all(t.b.home().join(".claude")).unwrap();
        fs::copy(signed.home().join(f), t.b.home().join(f)).unwrap();
    }
    t.b.play(CREW_CLAUDE);
    let landed = t.go(&line("x"));
    assert_eq!((landed.crew.as_slice(), landed.stay[0].name.as_str()), (&["w1".to_string()][..], "w2"));
    let log = t.log_file(&landed.cwd).with_file_name(format!("{worker}.jsonl"));
    assert!(fs::read_to_string(log).unwrap().contains(&landed.cwd));
    let file = t.b.home().join(".local/share/agent-deck/workers/d1/workers/w1.json");
    assert!(!file.exists(), "erst wenn der Chat dort aufgeht");

    let mut feed = Feed::open(&t.b, start(&t.b));
    feed.send(deck_core::remote::proto::ToServer::Accounts { accounts: vec![account("main", "eins")] });
    let spec = deck_core::remote::launch::ServerSpec { cwd: landed.cwd.clone(), ..as_account(&t.b, account("main", "eins"), 0, &["--resume", SID]) };
    let _win = t.b.attach(&spec);
    let rec = || fs::read_to_string(&file).ok().and_then(|s| serde_json::from_str::<Value>(&s).ok()).and_then(|v| WorkerRecord::parse(&v)).unwrap_or_default();
    wait("fertig", || rec().phase == Phase::Done);
    assert_eq!((rec().owner.session.as_deref(), rec().owner.shell.as_deref(), rec().cwd.as_str()), (Some(SID), Some("d1-A1-1"), landed.cwd.as_str()));
    let of_worker: Vec<_> = t.b.runs().into_iter().filter(|r| r.contains(&worker.to_string())).collect();
    assert!(of_worker.len() == 1 && of_worker[0][0] == landed.cwd, "{of_worker:?}");
    let said = fs::read_to_string(t.b.home().join("eingabe")).unwrap();
    assert!(said.contains(&format!("Your working directory is now {}", landed.cwd)) && said.contains("Mach dort weiter"), "{said}");
    let note = fs::read_to_string(t.b.home().join(".local/share/agent-deck/sessions/d1-A1-1").join(NOTE)).unwrap();
    assert!(note.contains("as before: w1.") && note.contains("w2 (its folder"), "{note}");
    assert!(!t.b.home().join(".local/share/agent-deck/moved").join(SID).join("crew.json").exists());
}
