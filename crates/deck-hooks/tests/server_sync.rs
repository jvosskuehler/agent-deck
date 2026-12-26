//! Der Abgleich auf dem Server: Dateien, Einstellungen, Repos, Arbeit in beide Richtungen.
#![cfg(unix)]

mod server_support;

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use deck_core::orphans::MARKER_VAR;
use deck_core::remote::moving::Checkout;
use deck_core::remote::proto::{ToDeck, ToServer};
use deck_core::remote::sync::ask::{Answer, Bring, IN, Local, OUT, Refreshed, Repo, Repos, Want};
use deck_core::remote::sync::{ANSWER, Done, Look, PUT, Put, PutFile, Seen, hash};
use serde_json::{Value, json};
use server_support::*;

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git").arg("-C").arg(dir).args(["-c", "user.name=t", "-c", "user.email=t@example.org"]).args(args).output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim_end().to_string()
}

fn call(b: &Box_, args: &[&str], input: &[u8]) -> (i32, String) {
    let mut c = b.server(args).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    c.stdin.take().unwrap().write_all(input).unwrap();
    let out = c.wait_with_output().unwrap();
    (out.status.code().unwrap_or(-1), String::from_utf8_lossy(&out.stdout).into_owned())
}

fn answer<T: serde::de::DeserializeOwned>(text: &str) -> T {
    serde_json::from_str(text.lines().find_map(|l| l.strip_prefix(ANSWER)).unwrap_or_else(|| panic!("{text}"))).unwrap()
}

fn tar(b: &Box_, files: &[(&str, &[u8])]) -> Vec<u8> {
    let d = b.home().join("tar");
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    files.iter().for_each(|(n, c)| fs::write(d.join(n), c).unwrap());
    Command::new("tar").args(["cf", "-", "-C"]).arg(&d).args(files.iter().map(|f| f.0)).output().unwrap().stdout
}

fn put(b: &Box_, p: &Put, bytes: &[&str]) -> (i32, String) {
    let head = serde_json::to_vec(p).unwrap();
    let names: Vec<String> = (0..bytes.len()).map(|i| i.to_string()).collect();
    let mut files: Vec<(&str, &[u8])> = vec![(PUT, &head)];
    files.extend(names.iter().map(String::as_str).zip(bytes.iter().map(|t| t.as_bytes())));
    call(b, &["sync-put"], &tar(b, &files))
}

fn saved(b: &Box_) -> Vec<String> {
    let out = Command::new("find").arg(b.home().join(".local/share/agent-deck/sync/saved")).args(["-type", "f", "-printf", "%f\n"]).output().unwrap();
    let mut v: Vec<String> = String::from_utf8_lossy(&out.stdout).lines().map(String::from).collect();
    v.sort();
    v
}

#[test]
fn a_file_changes_only_when_the_laptop_knew_its_state() {
    let b = Box_::new();
    let c = b.home().join(".claude");
    let mem = c.join("projects/-r/memory");
    fs::create_dir_all(&mem).unwrap();
    fs::create_dir_all(c.join("skills/alt")).unwrap();
    fs::write(c.join("CLAUDE.md"), "eigene").unwrap();
    fs::write(c.join("skills/alt/SKILL.md"), "weg").unwrap();
    fs::write(mem.join("a.md"), "von hier\n").unwrap();
    fs::write(mem.join(".b.md.tmp"), "halb").unwrap();
    let p = |f: &str| c.join(f).to_string_lossy().into_owned();

    let ask = Look { paths: vec![p("CLAUDE.md"), p("fehlt.md")], memories: true, read: vec![p("projects/-r/memory/a.md")] };
    let seen: Seen = answer(&call(&b, &["sync-look"], &serde_json::to_vec(&ask).unwrap()).1);
    assert_eq!(seen.files, BTreeMap::from([(p("CLAUDE.md"), hash(b"eigene")), (p("projects/-r/memory/a.md"), hash("von hier\n".as_bytes()))]));
    assert_eq!(seen.texts.values().collect::<Vec<_>>(), ["von hier\n"]);

    let file = |path: &str, expect: Option<&str>, save, remove| PutFile { path: p(path), expect: expect.map(|t| hash(t.as_bytes())), save, remove };
    let all = Put {
        files: vec![
            file("CLAUDE.md", Some("eigene"), true, false),
            file("projects/-r/memory/a.md", Some("alt"), false, false),
            file("scripts/x.sh", None, false, false),
            file("skills/alt/SKILL.md", Some("weg"), true, true),
        ],
        settings: None,
    };
    let done: Done = answer(&put(&b, &all, &["neu", "falsch", "#!/bin/sh\n", ""]).1);
    assert_eq!(done.skipped, [p("projects/-r/memory/a.md")]);
    let text = |f: &str| fs::read_to_string(c.join(f)).unwrap();
    assert_eq!((text("CLAUDE.md").as_str(), text("projects/-r/memory/a.md").as_str()), ("neu", "von hier\n"));
    assert!(Command::new(c.join("scripts/x.sh")).status().unwrap().success(), "ausführbar");
    assert!(!c.join("skills/alt").exists() && c.join("skills").exists(), "leerer Ordner weg, mehr nicht");
    assert_eq!(saved(&b), ["CLAUDE.md", "SKILL.md"]);
}

#[test]
fn settings_of_the_laptop_join_those_of_the_server() {
    let b = Box_::new();
    let file = b.home().join(".claude/settings.json");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, r#"{"theme":"dark","eigenes":1}"#).unwrap();
    let send = |v: Value| put(&b, &Put { files: vec![], settings: Some(v.as_object().unwrap().clone()) }, &[]).0;
    let now = || serde_json::from_str::<Value>(&fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(send(json!({"theme": "light", "tui": "x"})), 0);
    assert_eq!(now(), json!({"theme": "light", "eigenes": 1, "tui": "x"}));
    assert_eq!(send(json!({"theme": "light"})), 0);
    assert_eq!(now(), json!({"theme": "light", "eigenes": 1}));
    assert_eq!(saved(&b), ["settings.json"], "nur die Fassung von vorher");
    fs::write(&file, "{ halb").unwrap();
    assert_eq!(send(json!({"theme": "x"})), 1);
    assert_eq!(fs::read_to_string(&file).unwrap(), "{ halb");
}

/// Ein Repo bei „origin“ mit einem Commit.
fn origin(b: &Box_) -> (PathBuf, String) {
    let o = b.home().join("origin/tool.git");
    fs::create_dir_all(&o).unwrap();
    git(&o, &["init", "-q", "-b", "main"]);
    fs::write(o.join("a.txt"), "eins\n").unwrap();
    git(&o, &["add", "-A"]);
    git(&o, &["commit", "-qm", "eins"]);
    let url = format!("file://{}", o.display());
    (o, url)
}

fn refresh(b: &Box_, url: &str) -> Refreshed {
    let root = b.home().join("repos").to_string_lossy().into_owned();
    let all = ["tool", "api"].map(|p| Repo { path: p.into(), origin: url.into() }).to_vec();
    answer(&call(b, &["repos"], &serde_json::to_vec(&Repos { root, all, author: Some(("Jö".into(), "j@example.org".into())) }).unwrap()).1)
}

#[test]
fn repos_are_cloned_and_follow_origin_unless_someone_works_there() {
    let b = Box_::new();
    let (o, url) = origin(&b);
    let r = refresh(&b, &url);
    assert_eq!(r.cloned, ["tool"]);
    let config = fs::read_to_string(b.home().join(".gitconfig")).unwrap();
    assert!(config.contains("name = Jö") && config.contains("email = j@example.org"), "{config}");
    fs::write(b.home().join(".gitconfig"), config.replace("Jö", "Eigen")).unwrap();
    assert_eq!(r.failed.len(), 1, "unter `api` liegt etwas anderes: {r:?}");
    let tool = b.home().join("repos/tool");
    let next = |t: &str| {
        fs::write(o.join("a.txt"), t).unwrap();
        git(&o, &["commit", "-qam", t]);
    };
    next("zwei");
    refresh(&b, &url);
    assert!(fs::read_to_string(b.home().join(".gitconfig")).unwrap().contains("Eigen"), "der Name des Servers bleibt");
    assert_eq!(fs::read_to_string(tool.join("a.txt")).unwrap(), "zwei");
    fs::write(tool.join("neu.txt"), "offen").unwrap();
    next("drei");
    refresh(&b, &url);
    assert_eq!(fs::read_to_string(tool.join("a.txt")).unwrap(), "zwei", "offene Arbeit: nur die Refs");
    assert_eq!(git(&tool, &["rev-parse", "origin/main"]), git(&o, &["rev-parse", "HEAD"]));
}

fn on(b: &Box_) -> Feed {
    let mut f = Feed::open(b, start(b));
    f.send(ToServer::Sync { on: true });
    f
}

#[test]
fn work_done_here_waits_for_the_laptop_and_its_own_does_not_come_back() {
    let b = Box_::new();
    let (_, url) = origin(&b);
    refresh(&b, &url);
    let tool = b.home().join("repos/tool");
    git(&tool, &["branch", "nur-origin"]);
    git(&tool, &["worktree", "add", "-q", "-b", "fix/hier", "../wt/1-tool"]);
    let wt = b.home().join("repos/wt/1-tool");
    // „Seit“ steht erst nach dem ersten Verbinden fest; Uhren laufen in ganzen Sekunden.
    fs::create_dir_all(b.home().join(".local/share/agent-deck/sync")).unwrap();
    fs::write(b.home().join(".local/share/agent-deck/sync/since"), "1000").unwrap();
    fs::write(wt.join("b.txt"), "fertig\n").unwrap();
    git(&wt, &["add", "-A"]);
    git(&wt, &["commit", "-qm", "fertig"]);
    fs::write(wt.join("c.txt"), "offen\n").unwrap();
    let mut f = on(&b);
    let m = f.until("Arbeit", |m| matches!(m, ToDeck::Out { .. }));
    let ToDeck::Out { repos } = m else { unreachable!() };
    assert_eq!(repos.keys().collect::<Vec<_>>(), ["tool"]);

    let laptop = b.home().join("laptop");
    Command::new("git").args(["clone", "-q", &url]).arg(&laptop).status().unwrap();
    git(&laptop, &["fetch", "-q", "--prune", &tool.to_string_lossy(), &format!("+{OUT}/*:{IN}/*")]);
    assert_eq!(git(&laptop, &["for-each-ref", IN, "--format=%(refname:lstrip=2)"]), "server/fix/hier\nserver/fix/hier+open");
    assert_eq!(git(&laptop, &["show", "server/fix/hier+open:c.txt"]), "offen");
    assert_eq!(git(&wt, &["status", "--porcelain"]), "?? c.txt", "am Ordner ändert sich nichts");
}

#[test]
fn a_chat_fetches_a_checkout_from_the_laptop() {
    let b = Box_::new();
    let (_, url) = origin(&b);
    refresh(&b, &url);
    let laptop = b.home().join("laptop");
    Command::new("git").args(["clone", "-q", &url]).arg(&laptop).status().unwrap();
    git(&laptop, &["checkout", "-q", "-b", "fix/dort"]);
    fs::write(laptop.join("b.txt"), "dort\n").unwrap();
    git(&laptop, &["add", "-A"]);
    git(&laptop, &["commit", "-qm", "dort"]);
    let pack = b.home().join("p.pack");
    git(&laptop, &["update-ref", deck_core::remote::moving::REF, "HEAD"]);
    git(&laptop, &["bundle", "create", "-q", &pack.to_string_lossy(), deck_core::remote::moving::REF]);

    let ask = |args: &[&str]| {
        let mut c = b.server(&["laptop"]);
        c.args(args).env(deck_workers::places::HOME_ENV, b.home().join(".local/share/agent-deck/workers/d1")).env(MARKER_VAR, "d1-A1-1").stdout(Stdio::piped());
        c.spawn().unwrap()
    };
    let text = |c: std::process::Child| {
        let o = c.wait_with_output().unwrap();
        (o.status.code().unwrap(), String::from_utf8_lossy(&o.stdout).into_owned())
    };
    assert!(text(ask(&["list"])).1.contains("not connected"), "ohne Laptop wartet niemand");

    let mut f = on(&b);
    f.until("Ports", |m| matches!(m, ToDeck::Ports { .. }));
    let c = ask(&["checkout", "wt/2-tool"]);
    let ToDeck::Ask { ask: q } = f.until("Frage", |m| matches!(m, ToDeck::Ask { .. })) else { unreachable!() };
    assert_eq!(q.want, Want::Checkout { path: "wt/2-tool".into() });
    let checkout = Checkout { from: r"C:\r\wt\2-tool".into(), path: "wt/2-tool".into(), main: "tool".into(), origin: url, branch: "fix/dort".into(), head: git(&laptop, &["rev-parse", "HEAD"]), work: String::new() };
    let bring = Bring { id: q.id, repos_root: b.home().join("repos").to_string_lossy().into_owned(), checkout: Some(checkout), ..Default::default() };
    let input = tar(&b, &[(PUT, &serde_json::to_vec(&bring).unwrap()), ("0.pack", &fs::read(&pack).unwrap())]);
    assert_eq!(call(&b, &["bring", "d1"], &input).0, 0);
    let (code, said) = text(c);
    assert!(code == 0 && said.contains("on branch fix/dort"), "{said}");
    assert_eq!(fs::read_to_string(b.home().join("repos/wt/2-tool/b.txt")).unwrap(), "dort\n");
    assert_eq!(git(&b.home().join("repos/tool"), &["for-each-ref", OUT]), "", "was vom Laptop kam, geht nicht zurück");

    let c = ask(&["list"]);
    let ToDeck::Ask { ask: q } = f.until("Liste", |m| matches!(m, ToDeck::Ask { ask } if ask.want == Want::List)) else { unreachable!() };
    let a = Bring { id: q.id, list: vec![Local { path: "wt/2-tool".into(), branch: "fix/dort".into() }], ..Default::default() };
    call(&b, &["bring", "d1"], &tar(&b, &[(PUT, &serde_json::to_vec(&a).unwrap())]));
    assert_eq!(text(c), (0, "wt/2-tool\tfix/dort\n".into()));
    let _ = Answer::default();
}

#[test]
fn a_port_opened_in_a_chat_is_reported_until_it_closes() {
    let b = Box_::new();
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port() % 20000 + 10000;
    let mut f = on(&b);
    b.tmux(&["new-session", "-d", "-s", "d1-A1-1", "python3", "-m", "http.server", &port.to_string(), "--bind", "127.0.0.1"]);
    f.until("Port", |m| matches!(m, ToDeck::Ports { all } if all.iter().any(|p| p.port == port && p.session == "d1-A1-1")));
    let seen = f.got.len();
    b.tmux(&["kill-session", "-t", "d1-A1-1"]);
    f.got.drain(..seen);
    f.until("Port zu", |m| matches!(m, ToDeck::Ports { all } if all.is_empty()));
}

#[test]
fn a_new_memory_is_announced() {
    let b = Box_::new();
    let mut f = on(&b);
    let first = f.until("Stand", |m| matches!(m, ToDeck::Memories { .. }));
    let mem = b.home().join(".claude/projects/-r/memory");
    fs::create_dir_all(&mem).unwrap();
    fs::write(mem.join("a.md"), "neu").unwrap();
    f.wait_longer("neuer Stand", |m| matches!(m, ToDeck::Memories { .. }) && *m != first);
}
