//! Ein eigenes `$HOME` mit gespieltem `claude`, dazu Fenster und Verbindung des Laptops.
#![allow(dead_code)] // nicht jede Testdatei braucht alles

pub mod accounts;

use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use deck_core::remote::launch::{ServerSpec, encode};
use deck_core::remote::proto::{self, ToDeck, ToServer};

pub const EXE: &str = env!("CARGO_BIN_EXE_deck-server");
pub const REPORT: &str = env!("CARGO_BIN_EXE_deck-report");

/// Schreibt seine Argumente auf, meldet sich über den echten Hook und wartet.
const CLAUDE: &str = r#"#!/bin/bash
if [ "$1" = auth ]; then echo '{"loggedIn": true, "loginExpiresAt": "2099-01-01T00:00:00Z"}'; exit 0; fi
printf '%s\n' "$@" "--" >> "$HOME/args.txt"
t="$HOME/.claude/projects/p/00000000-0000-4000-8000-000000000001.jsonl"
mkdir -p "$(dirname "$t")"; echo '{"n":"ü1"}' >> "$t"
printf '{"session_id":"00000000-0000-4000-8000-000000000001","transcript_path":"%s","hook_event_name":"UserPromptSubmit","prompt":"hallo"}' "$t" | REPORT thinking
while read -r line; do [ "$line" = quit ] && exit 0; done
"#;

pub struct Box_ {
    pub dir: tempfile::TempDir,
}

impl Box_ {
    pub fn new() -> Box_ {
        let b = Box_ { dir: tempfile::tempdir().unwrap() };
        std::fs::create_dir_all(b.home().join("bin")).unwrap();
        std::fs::create_dir_all(b.home().join("repos/api/.git")).unwrap();
        std::fs::write(b.home().join("repos/api/.git/HEAD"), "ref: refs/heads/main\n").unwrap();
        std::fs::write(b.home().join(".bash_profile"), "export PATH=$HOME/bin:$PATH\n").unwrap();
        b.play(CLAUDE);
        b
    }

    /// `script` als `claude`; `REPORT` darin ist der echte Hook.
    pub fn play(&self, script: &str) {
        let claude = self.home().join("bin/claude");
        std::fs::write(&claude, script.replace("REPORT", REPORT)).unwrap();
        std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    pub fn home(&self) -> PathBuf {
        self.dir.path().to_path_buf()
    }

    pub fn server(&self, args: &[&str]) -> Command {
        let mut c = Command::new(EXE);
        c.args(args).env("HOME", self.home()).env("TMUX_TMPDIR", self.home()).env("TERM", "xterm-256color").env("SHELL", "/bin/bash");
        c.env_remove("TMUX").env_remove("XDG_RUNTIME_DIR").env_remove("DBUS_SESSION_BUS_ADDRESS");
        c
    }

    pub fn tmux(&self, args: &[&str]) -> String {
        let o = Command::new("tmux").args(["-L", "agent-deck"]).args(args).env("TMUX_TMPDIR", self.home()).env_remove("TMUX").output().unwrap();
        String::from_utf8_lossy(&o.stdout).into_owned()
    }

    pub fn spec(&self, name: &str, args: &[&str]) -> ServerSpec {
        let cwd = self.home().join("repos/api").to_string_lossy().into_owned();
        ServerSpec { name: name.into(), slot: "A1".into(), cwd, args: args.iter().map(|s| s.to_string()).collect(), remote_control: "api A1".into(), ..Default::default() }
    }

    /// Anhängen wie über `ssh -tt`; `script` spielt das Terminal.
    pub fn attach(&self, spec: &ServerSpec) -> Child {
        self.attach_to(spec, Stdio::null())
    }

    /// `screen` bekommt, was das Terminal gezeichnet bekäme.
    pub fn attach_to(&self, spec: &ServerSpec, screen: Stdio) -> Child {
        let line = format!("{EXE} attach {}", encode(spec));
        let mut c = self.server(&[]);
        let envs: Vec<(std::ffi::OsString, Option<std::ffi::OsString>)> = c.get_envs().map(|(k, v)| (k.into(), v.map(Into::into))).collect();
        c = Command::new("script");
        c.args(["-qefc", &line, "/dev/null"]).stdin(Stdio::piped()).stdout(screen).stderr(Stdio::null());
        for (k, v) in envs {
            match v {
                Some(v) => c.env(k, v),
                None => c.env_remove(k),
            };
        }
        c.spawn().unwrap()
    }

    pub fn runs(&self) -> Vec<Vec<String>> {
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

pub fn wait(what: &str, mut f: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(15);
    while !f() {
        assert!(Instant::now() < until, "nicht eingetreten: {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

pub fn exit_code(c: &mut Child) -> i32 {
    let mut code = None;
    wait("Ende des Fensters", || {
        code = c.try_wait().unwrap();
        code.is_some()
    });
    code.unwrap().code().unwrap_or(-1)
}

pub struct Feed {
    pub child: Child,
    pub stdin: ChildStdin,
    rx: Receiver<ToDeck>,
    pub got: Vec<ToDeck>,
}

impl Feed {
    pub fn open(b: &Box_, start: ToServer) -> Feed {
        let mut child = b.server(&["feed"]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let mut stdin = child.stdin.take().unwrap();
        stdin.write_all(proto::encode(&start).as_bytes()).unwrap();
        let out = BufReader::new(child.stdout.take().unwrap());
        let (tx, rx) = channel();
        std::thread::spawn(move || out.lines().map_while(Result::ok).filter_map(|l| proto::decode(&l)).all(|m| tx.send(m).is_ok()));
        Feed { child, stdin, rx, got: vec![] }
    }

    pub fn until(&mut self, what: &str, f: impl Fn(&ToDeck) -> bool) -> ToDeck {
        self.within(Duration::from_secs(15), what, f)
    }

    /// Für alles, wonach der Server nur alle 20 s sieht.
    pub fn wait_longer(&mut self, what: &str, f: impl Fn(&ToDeck) -> bool) -> ToDeck {
        self.within(Duration::from_secs(40), what, f)
    }

    fn within(&mut self, time: Duration, what: &str, f: impl Fn(&ToDeck) -> bool) -> ToDeck {
        // Die Reihenfolge der Meldungen ist frei: auch schon Angekommenes zählt.
        if let Some(m) = self.got.iter().find(|m| f(m)) {
            return m.clone();
        }
        let end = Instant::now() + time;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            let m = self.rx.recv_timeout(left).unwrap_or_else(|_| panic!("{what} kam nicht; da war: {:?}", self.got));
            self.got.push(m.clone());
            if f(&m) {
                return m;
            }
        }
    }

    pub fn send(&mut self, m: ToServer) {
        self.stdin.write_all(proto::encode(&m).as_bytes()).unwrap();
    }
}

pub fn start(b: &Box_) -> ToServer {
    ToServer::Start { deck: "d1".into(), repos_root: b.home().join("repos").to_string_lossy().into_owned(), files: Default::default(), logs: Default::default() }
}
