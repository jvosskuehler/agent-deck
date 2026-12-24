//! `deck-server` mit echtem `tmux` und einem gespielten `claude`, in einem eigenen `$HOME`.
#![cfg(unix)]

use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use deck_core::remote::launch::{EXIT_BUSY, GitCall, ServerSpec, encode};
use deck_core::remote::proto::{self, ToDeck, ToServer};

const EXE: &str = env!("CARGO_BIN_EXE_deck-server");
const REPORT: &str = env!("CARGO_BIN_EXE_deck-report");

/// Schreibt seine Argumente auf, meldet sich über den echten Hook und wartet.
const CLAUDE: &str = r#"#!/bin/bash
if [ "$1" = auth ]; then echo '{"loggedIn": true, "loginExpiresAt": "2099-01-01T00:00:00Z"}'; exit 0; fi
printf '%s\n' "$@" "--" >> "$HOME/args.txt"
t="$HOME/.claude/projects/p/sid-0001-0000-0000-000000000001.jsonl"
mkdir -p "$(dirname "$t")"; echo '{"n":"ü1"}' >> "$t"
printf '{"session_id":"00000000-0000-4000-8000-000000000001","transcript_path":"%s","hook_event_name":"UserPromptSubmit","prompt":"hallo"}' "$t" | REPORT thinking
while read -r line; do [ "$line" = quit ] && exit 0; done
"#;

struct Box_ {
    dir: tempfile::TempDir,
}

impl Box_ {
    fn new() -> Box_ {
        let b = Box_ { dir: tempfile::tempdir().unwrap() };
        std::fs::create_dir_all(b.home().join("bin")).unwrap();
        std::fs::create_dir_all(b.home().join("repos/api/.git")).unwrap();
        std::fs::write(b.home().join("repos/api/.git/HEAD"), "ref: refs/heads/main\n").unwrap();
        std::fs::write(b.home().join(".bash_profile"), "export PATH=$HOME/bin:$PATH\n").unwrap();
        let claude = b.home().join("bin/claude");
        std::fs::write(&claude, CLAUDE.replace("REPORT", REPORT)).unwrap();
        std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
        b
    }

    fn home(&self) -> PathBuf {
        self.dir.path().to_path_buf()
    }

    fn server(&self, args: &[&str]) -> Command {
        let mut c = Command::new(EXE);
        c.args(args).env("HOME", self.home()).env("TMUX_TMPDIR", self.home()).env("TERM", "xterm-256color").env("SHELL", "/bin/bash");
        c.env_remove("TMUX").env_remove("XDG_RUNTIME_DIR").env_remove("DBUS_SESSION_BUS_ADDRESS");
        c
    }

    fn tmux(&self, args: &[&str]) -> String {
        let o = Command::new("tmux").args(["-L", "agent-deck"]).args(args).env("TMUX_TMPDIR", self.home()).env_remove("TMUX").output().unwrap();
        String::from_utf8_lossy(&o.stdout).into_owned()
    }

    fn spec(&self, name: &str, args: &[&str]) -> ServerSpec {
        let cwd = self.home().join("repos/api").to_string_lossy().into_owned();
        ServerSpec { name: name.into(), slot: "A1".into(), cwd, args: args.iter().map(|s| s.to_string()).collect(), remote_control: "api A1".into(), ..Default::default() }
    }

    /// Anhängen wie über `ssh -tt`; `script` spielt das Terminal.
    fn attach(&self, spec: &ServerSpec) -> Child {
        let line = format!("{EXE} attach {}", encode(spec));
        let mut c = self.server(&[]);
        let envs: Vec<(std::ffi::OsString, Option<std::ffi::OsString>)> = c.get_envs().map(|(k, v)| (k.into(), v.map(Into::into))).collect();
        c = Command::new("script");
        c.args(["-qefc", &line, "/dev/null"]).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null());
        for (k, v) in envs {
            match v {
                Some(v) => c.env(k, v),
                None => c.env_remove(k),
            };
        }
        c.spawn().unwrap()
    }

    fn runs(&self) -> Vec<Vec<String>> {
        let t = std::fs::read_to_string(self.home().join("args.txt")).unwrap_or_default();
        let mut out: Vec<Vec<String>> = vec![vec![]];
        for l in t.lines() {
            if l == "--" { out.push(vec![]) } else { out.last_mut().unwrap().push(l.into()) }
        }
        out.pop();
        out
    }
}

impl Drop for Box_ {
    fn drop(&mut self) {
        self.tmux(&["kill-server"]);
    }
}

fn wait(what: &str, mut f: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(15);
    while !f() {
        assert!(Instant::now() < until, "nicht eingetreten: {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn exit_code(c: &mut Child) -> i32 {
    let mut code = None;
    wait("Ende des Fensters", || {
        code = c.try_wait().unwrap();
        code.is_some()
    });
    code.unwrap().code().unwrap_or(-1)
}

struct Feed {
    child: Child,
    stdin: ChildStdin,
    rx: Receiver<ToDeck>,
    got: Vec<ToDeck>,
}

impl Feed {
    fn open(b: &Box_, start: ToServer) -> Feed {
        let mut child = b.server(&["feed"]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let mut stdin = child.stdin.take().unwrap();
        stdin.write_all(proto::encode(&start).as_bytes()).unwrap();
        let out = BufReader::new(child.stdout.take().unwrap());
        let (tx, rx) = channel();
        std::thread::spawn(move || out.lines().map_while(Result::ok).filter_map(|l| proto::decode(&l)).all(|m| tx.send(m).is_ok()));
        Feed { child, stdin, rx, got: vec![] }
    }

    fn until(&mut self, what: &str, f: impl Fn(&ToDeck) -> bool) -> ToDeck {
        // Die Reihenfolge der Meldungen ist frei: auch schon Angekommenes zählt.
        if let Some(m) = self.got.iter().find(|m| f(m)) {
            return m.clone();
        }
        let end = Instant::now() + Duration::from_secs(15);
        loop {
            let left = end.saturating_duration_since(Instant::now());
            let m = self.rx.recv_timeout(left).unwrap_or_else(|_| panic!("{what} kam nicht; da war: {:?}", self.got));
            self.got.push(m.clone());
            if f(&m) {
                return m;
            }
        }
    }

    fn send(&mut self, m: ToServer) {
        self.stdin.write_all(proto::encode(&m).as_bytes()).unwrap();
    }
}

fn start(b: &Box_) -> ToServer {
    ToServer::Start { deck: "d1".into(), repos_root: b.home().join("repos").to_string_lossy().into_owned(), files: Default::default(), logs: Default::default() }
}

#[test]
fn a_dropped_connection_leaves_the_agent_running_and_the_next_one_finds_it() {
    let b = Box_::new();
    let spec = b.spec("d1-A1-1", &["--model", "opus[1m]", "Mach's; \"gut\" $HOME"]);
    let mut first = b.attach(&spec);
    wait("claude läuft", || b.runs().len() == 1);
    let args = &b.runs()[0];
    assert_eq!(args[2..], ["--remote-control", "api A1", "--model", "opus[1m]", "Mach's; \"gut\" $HOME"]);

    first.kill().unwrap();
    first.wait().unwrap();
    let mut second = b.attach(&spec);
    wait("wieder angehängt", || b.tmux(&["list-clients"]).lines().count() == 1);
    assert_eq!(b.runs().len(), 1, "kein zweites claude");

    b.tmux(&["send-keys", "-t", "d1-A1-1", "quit", "Enter"]);
    wait("Ende gemerkt", || b.home().join(".local/share/agent-deck/sessions/d1-A1-1/ended").exists());
    b.tmux(&["send-keys", "-t", "d1-A1-1", "exit", "Enter"]);
    assert_eq!(exit_code(&mut second), 0, "selbst beendet: das Fenster darf zu");
}

#[test]
fn after_a_reboot_the_same_session_resumes_with_and_without_the_laptop() {
    let b = Box_::new();
    let mut win = b.attach(&b.spec("d1-A1-1", &["--model", "opus", "Erste Frage"]));
    let state = b.home().join(".local/share/agent-deck/sessions/d1-A1-1/state/A1.json");
    wait("Hook gemeldet", || state.exists());
    b.tmux(&["kill-server"]);
    assert_eq!(exit_code(&mut win), 75, "nicht gewollt: das Fenster versucht es weiter");

    assert!(b.server(&["boot"]).status().unwrap().success());
    wait("fortgesetzt", || b.runs().len() == 2);
    let args = b.runs().pop().unwrap();
    assert_eq!(args[4..], ["--resume", "00000000-0000-4000-8000-000000000001", "--model", "opus"], "ohne die erste Frage");
    assert!(b.server(&["boot"]).status().unwrap().success());
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(b.runs().len(), 2, "ein zweiter Lauf öffnet nichts doppelt");
}

#[test]
fn the_feed_reports_the_state_the_transcript_the_branch_and_ends_a_session() {
    let b = Box_::new();
    let mut f = Feed::open(&b, start(&b));
    f.until("Repos", |m| matches!(m, ToDeck::Repos { dirs, .. } if dirs == &["api"]));
    f.until("Anmeldung", |m| matches!(m, ToDeck::Login { ok: true, until: Some(_) }));
    let _win = b.attach(&b.spec("d1-A1-1", &[]));
    let ToDeck::File { stamp, text, .. } = f.until("Zustand", |m| matches!(m, ToDeck::File { file, .. } if file == "json")) else { unreachable!() };
    assert!(text.contains("\"prompt\":\"hallo\"") && text.contains("/repos/api"), "{text}");
    let ToDeck::Log { path, off, text } = f.until("Transcript", |m| matches!(m, ToDeck::Log { .. })) else { unreachable!() };
    assert_eq!((off, text.as_str()), (0, "{\"n\":\"ü1\"}\n"));
    f.until("Branch", |m| matches!(m, ToDeck::Head { head, .. } if head.contains("refs/heads/main")));
    f.until("laufende Sitzung", |m| matches!(m, ToDeck::Live { sessions } if sessions.iter().any(|s| s.session_id.ends_with("001"))));

    // Eine halbe Zeile wartet, bis sie ganz ist.
    let mut log = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
    log.write_all(b"{\"n\":").unwrap();
    std::thread::sleep(Duration::from_millis(600));
    log.write_all(b"2}\n").unwrap();
    f.until("nächste Zeile", |m| matches!(m, ToDeck::Log { text, off, .. } if text == "{\"n\":2}\n" && *off == 12));

    // Neue Verbindung mit dem, was das Deck schon hat: nichts kommt doppelt.
    f.child.kill().unwrap();
    f.child.wait().unwrap();
    let mut again = start(&b);
    if let ToServer::Start { files, logs, .. } = &mut again {
        files.insert("d1-A1-1/json".into(), stamp);
        logs.insert(path, 20);
    }
    let mut f = Feed::open(&b, again);
    f.until("Branch", |m| matches!(m, ToDeck::Head { .. }));
    assert!(!f.got.iter().any(|m| matches!(m, ToDeck::File { .. } | ToDeck::Log { .. })), "{:?}", f.got);
    f.got.clear();
    f.send(ToServer::Resend { name: "d1-A1-1".into() });
    f.until("noch einmal", |m| matches!(m, ToDeck::File { .. }));
    f.send(ToServer::Kill { name: "d1-A1-1".into() });
    f.until("beendet", |m| matches!(m, ToDeck::Killed { .. }));
    assert_eq!(b.tmux(&["list-sessions"]), "");
    assert!(!b.home().join(".local/share/agent-deck/sessions/d1-A1-1").exists());
}

#[test]
fn the_feed_ends_with_its_connection() {
    let b = Box_::new();
    let mut f = Feed::open(&b, start(&b));
    f.until("Begrüßung", |m| matches!(m, ToDeck::Hello { .. }));
    drop(f.stdin);
    wait("Ende", || f.child.try_wait().unwrap().is_some());
}

#[test]
fn adopted_rules_never_overwrite_without_keeping_the_old_file() {
    let b = Box_::new();
    let inc = b.home().join(".local/share/agent-deck/incoming/.claude");
    let dst = b.home().join(".claude/CLAUDE.md");
    std::fs::create_dir_all(dst.parent().unwrap()).unwrap();
    std::fs::write(&dst, "vom Server").unwrap();
    for text in ["eins", "zwei"] {
        std::fs::create_dir_all(inc.join("rules")).unwrap();
        std::fs::write(inc.join("CLAUDE.md"), text).unwrap();
        std::fs::write(inc.join("rules/a.md"), "neu").unwrap();
        assert!(b.server(&["adopt"]).status().unwrap().success());
    }
    assert_eq!(std::fs::read_to_string(&dst).unwrap(), "zwei");
    assert_eq!(std::fs::read_to_string(b.home().join(".claude/CLAUDE.md.before-agent-deck")).unwrap(), "vom Server");
    assert_eq!(std::fs::read_to_string(b.home().join(".claude/rules/a.md")).unwrap(), "neu");
    assert!(!b.home().join(".local/share/agent-deck/incoming").exists());
}

#[test]
fn a_worktree_somebody_works_in_is_never_removed_and_uncommitted_work_never_lost() {
    let b = Box_::new();
    let sh = |line: &str| {
        let o = Command::new("bash").args(["-c", line]).current_dir(b.home()).env("HOME", b.home()).output().unwrap();
        assert!(o.status.success(), "{line}: {}", String::from_utf8_lossy(&o.stderr));
    };
    sh("git init -q r && cd r && git -c user.name=a -c user.email=a@b commit -q --allow-empty -m x && git worktree add -q ../r.wt/one -b one && git worktree add -q '../r.wt/z wei' -b two");
    let (root, one, two) = (b.home().join("r"), b.home().join("r.wt/one"), b.home().join("r.wt/z wei"));
    let git = |dir: &PathBuf, args: &[&str]| {
        let call = GitCall { dir: dir.to_string_lossy().into_owned(), args: args.iter().map(|a| a.to_string()).collect() };
        let o = b.server(&["git", &encode(&call)]).output().unwrap();
        (o.status.code().unwrap(), String::from_utf8_lossy(&o.stdout).trim().to_string())
    };
    let remove = |p: &PathBuf| git(&root, &["worktree", "remove", &p.to_string_lossy()]).0;
    assert_eq!(git(&one, &["symbolic-ref", "--quiet", "--short", "HEAD"]), (0, "one".into()));

    std::fs::create_dir_all(one.join("sub")).unwrap();
    let mut shell = Command::new("sleep").arg("60").current_dir(one.join("sub")).spawn().unwrap();
    assert_eq!(remove(&one), EXIT_BUSY, "eine Shell steht darin");
    shell.kill().unwrap();
    shell.wait().unwrap();

    // Ein Agent hat ihn gemeldet, sitzt selbst aber woanders.
    let _win = b.attach(&b.spec("d2-A1-1", &[]));
    let state = b.home().join(".local/share/agent-deck/sessions/d2-A1-1/state");
    wait("Sitzung", || state.join("A1.json").exists());
    std::fs::write(state.join("A1.worktree"), format!("{}\n", one.display())).unwrap();
    assert_eq!(remove(&one), EXIT_BUSY, "gemeldet von einer anderen Sitzung");
    std::fs::remove_file(state.join("A1.worktree")).unwrap();

    std::fs::write(one.join("neu.txt"), "Arbeit").unwrap();
    assert!(![0, EXIT_BUSY].contains(&remove(&one)) && one.join("neu.txt").exists(), "git verweigert");
    std::fs::remove_file(one.join("neu.txt")).unwrap();
    assert_eq!((remove(&one), remove(&two)), (0, 0));
    assert!(!one.exists() && !two.exists());
}

#[test]
fn a_picture_reaches_claude_as_a_pasted_path() {
    let b = Box_::new();
    let _win = b.attach(&b.spec("d1-A1-1", &[]));
    wait("claude läuft", || b.runs().len() == 1);
    let paste = |name: &str, bytes: &[u8]| {
        let mut c = b.server(&["paste", name]).stdin(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
        c.stdin.take().unwrap().write_all(bytes).unwrap();
        c.wait().unwrap().code().unwrap()
    };
    let png = b"\x89PNG\r\n\x1a\nrest";
    assert_eq!(paste("d1-A1-1", png), 0);
    wait("Pfad im Fenster", || b.tmux(&["capture-pane", "-p", "-J", "-t", "d1-A1-1"]).contains("/sessions/d1-A1-1/pictures/"));
    let dir = b.home().join(".local/share/agent-deck/sessions/d1-A1-1/pictures");
    let files: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().collect();
    assert_eq!((files.len(), std::fs::read(files[0].path()).unwrap().as_slice()), (1, &png[..]));

    assert_ne!(paste("d1-A1-1", b"kein Bild"), 0);
    assert_ne!(paste("../../x", png), 0);
    assert_ne!(paste("d1-A9-9", png), 0, "die Sitzung gibt es nicht");
}

#[test]
fn typing_after_scrolling_up_reaches_claude_and_no_menu_of_tmux_ever_opens() {
    let b = Box_::new();
    let mut win = b.attach(&b.spec("d1-A1-1", &[]));
    wait("claude läuft", || b.runs().len() == 1 && b.tmux(&["list-clients"]).lines().count() == 1);
    let conf = b.home().join(".local/share/agent-deck/tmux.conf");
    assert_eq!(b.tmux(&["source-file", &conf.to_string_lossy()]), "", "auch ein zweites Mal fehlerfrei");
    let keys = b.tmux(&["list-keys"]);
    assert!(!keys.lines().any(|l| l.contains("display-menu") && l.contains("Pane ")), "{keys}");

    b.tmux(&["copy-mode", "-e", "-t", "d1-A1-1"]);
    let mode = || b.tmux(&["display", "-p", "-t", "d1-A1-1", "#{pane_in_mode}"]).trim().to_string();
    assert_eq!(mode(), "1");
    win.stdin.as_mut().unwrap().write_all("ä geht an".as_bytes()).unwrap();
    wait("getippt", || mode() == "0" && b.tmux(&["capture-pane", "-p", "-t", "d1-A1-1"]).contains("ä geht an"));
}
