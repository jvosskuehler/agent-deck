//! `deck-worker` auf dem Server: gespieltes `claude`, echte Prozesse und Verknüpfungen.
#![cfg(unix)]

mod server_support;

use std::collections::BTreeMap;
use std::path::PathBuf;

use deck_core::remote::proto::{ToDeck, ToServer};
use deck_core::worker::record::{Phase, WorkerRecord};
use serde_json::{Value, json};
use server_support::accounts::*;
use server_support::*;

/// Antwortet je Nachricht mit dem Konto, das der Slot gerade zeigt; bei „lange“ erst, wenn
/// `weiter` da ist.
const CLAUDE: &str = r#"#!/bin/bash
if [ "$1" = auth ]; then echo '{"loggedIn": true, "loginExpiresAt": "2099-01-01T00:00:00Z"}'; exit 0; fi
who() { grep -o '"accountUuid": *"[^"]*"' "$CLAUDE_CONFIG_DIR/.claude.json" | head -1 | cut -d'"' -f4; }
printf '%s\n' "slot=$AGENT_SLOT" "marke=$AGENT_DECK_SHELL" "$@" "--" >> "$HOME/args.txt"
echo '{"type":"system","subtype":"init","session_id":"00000000-0000-4000-8000-000000000009"}'
while read -r line; do
  a=$(who)
  case "$line" in *lange*|*fortgesetzt*) while [ ! -f "$HOME/weiter" ]; do sleep 0.1; done;; esac
  echo '{"type":"rate_limit_event","rate_limit_info":{"unifiedWindows":{"five_hour":{"utilization":0.42,"resetsAt":4000000000}}}}'
  echo "{\"type\":\"result\",\"subtype\":\"success\",\"is_error\":false,\"result\":\"fertig unter $a, jetzt $(who)\"}"
done
"#;

fn root(b: &Box_) -> PathBuf {
    b.home().join(".local/share/agent-deck/workers/d1")
}

fn worker(b: &Box_, args: &[&str]) -> (i32, String) {
    let mut c = b.server(&["worker"]);
    c.args(args).env("AGENT_DECK_WORKER_HOME", root(b)).env("AGENT_DECK_SHELL", "d1-A1-1").env("AGENT_SLOT", "A1");
    c.env("PATH", format!("{}:{}", b.home().join("bin").display(), std::env::var("PATH").unwrap()));
    let o = c.output().unwrap();
    (o.status.code().unwrap(), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
}

fn begin(b: &Box_, name: &str, prompt: &str, more: &[&str]) {
    let cwd = b.home().join("repos/api").to_string_lossy().into_owned();
    let (code, out) = worker(b, &[&["start", name, "--cwd", &cwd, "--prompt", prompt], more].concat());
    assert_eq!(code, 0, "{out}");
}

fn record(b: &Box_, name: &str) -> WorkerRecord {
    let v = std::fs::read_to_string(root(b).join(format!("workers/{name}.json"))).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok());
    v.as_ref().and_then(WorkerRecord::parse).unwrap_or_default()
}

fn budget(percent: &[(&str, i64)]) -> ToServer {
    let live = percent.iter().map(|(id, p)| (id.to_string(), json!({"ts": 1.0, "session": {"percent": p, "resets_at": 4e9}, "week": {"percent": 1, "resets_at": 4e9}})));
    ToServer::Budget { usage: BTreeMap::new(), live: live.collect(), limits: json!({"max_workers": 3, "per_account": 2, "week": {}}) }
}

/// Beendet am Schluss auch nach einem Fehlschlag jeden Arbeiter: er überlebte sonst den Test.
struct Held(Box_);

impl std::ops::Deref for Held {
    type Target = Box_;
    fn deref(&self) -> &Box_ {
        &self.0
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        for e in std::fs::read_dir(root(self).join("workers")).into_iter().flatten().flatten() {
            if let Some(name) = e.file_name().to_string_lossy().strip_suffix(".json").filter(|n| !n.contains('.')) {
                worker(self, &["stop", name]);
            }
        }
    }
}

/// Drei angemeldete Konten, die Verbindung des Laptops steht und hat alles geschickt.
fn connected(percent: &[(&str, i64)]) -> (Held, Feed) {
    let b = Held(signed_in());
    b.play(CLAUDE);
    let mut f = Feed::open(&b, start(&b));
    f.send(ToServer::Accounts { accounts: three() });
    f.send(budget(percent));
    wait("Verbrauch angekommen", || root(&b).join("budget.json").exists() && root(&b).join("worker_limits.json").exists());
    (b, f)
}

#[test]
fn a_worker_runs_on_the_account_with_room_and_the_deck_sees_it_come_and_go() {
    let (b, mut f) = connected(&[("main", 95), ("zwei", 95), ("drei", 5)]);
    begin(&b, "w1", "lange Arbeit", &[]);
    wait("läuft", || record(&b, "w1").phase == Phase::Running);
    let m = f.until("Arbeiter", |m| matches!(m, ToDeck::Workers { all } if all.iter().any(|w| w.phase == Phase::Running)));
    let ToDeck::Workers { all } = m else { unreachable!() };
    assert_eq!((all[0].name.as_str(), all[0].owner.shell.as_deref()), ("w1", Some("d1-A1-1")));
    assert_eq!(std::fs::read_link(root(&b).join("slots/w1")).unwrap(), folder(&b, "drei"));
    std::fs::write(b.home().join("weiter"), "").unwrap();
    assert_eq!(worker(&b, &["wait", "w1", "--timeout", "15"]), (0, "fertig unter drei, jetzt drei\n".into()));
    assert_eq!(b.runs()[0][..2], ["slot=", "marke="], "ein Arbeiter ist keine Kachel");
    f.until("Verbrauch", |m| matches!(m, ToDeck::Usage { account, text } if account == "drei" && text.contains("42")));
    f.until("weg", |m| matches!(m, ToDeck::Workers { all } if all.is_empty()));
    assert!(!root(&b).join("slots/w1").exists());
}

#[test]
fn a_running_worker_changes_its_account_without_a_restart() {
    let (b, _f) = connected(&[("main", 95), ("zwei", 5), ("drei", 50)]);
    begin(&b, "w1", "lange Arbeit", &["--account", "zwei"]);
    wait("läuft", || record(&b, "w1").phase == Phase::Running);
    let before = record(&b, "w1").claude;
    let (code, out) = worker(&b, &["switch", "w1", "--to", "drei"]);
    assert_eq!((code, out.trim()), (0, "w1: zwei -> drei"));
    std::fs::write(b.home().join("weiter"), "").unwrap();
    assert_eq!(worker(&b, &["wait", "w1", "--timeout", "15"]).1.trim(), "fertig unter zwei, jetzt drei");
    assert!(before.is_some() && b.runs().len() == 1);
}

#[test]
fn a_worker_outlives_its_chat_and_stops_only_when_told() {
    let (b, mut f) = connected(&[("main", 95), ("zwei", 5), ("drei", 50)]);
    // Wie im Chat: innerhalb der tmux-Sitzung gestartet, die danach endet.
    let line = format!("export HOME={} AGENT_DECK_WORKER_HOME={} PATH={}:$PATH; {EXE} worker start w1 --cwd {} --prompt lange; sleep 60", b.home().display(), root(&b).display(), b.home().join("bin").display(), b.home().display());
    b.tmux(&["new-session", "-d", "-s", "d1-A1-1", &line]);
    wait("läuft", || record(&b, "w1").phase == Phase::Running);
    f.send(ToServer::Kill { name: "d1-A1-1".into() });
    f.until("Chat zu", |m| matches!(m, ToDeck::Killed { .. }));
    std::thread::sleep(std::time::Duration::from_millis(500));
    let pid = record(&b, "w1").claude.unwrap().pid;
    let alive = || std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|s| !s.contains(") Z "));
    assert!(alive() && worker(&b, &["list"]).1.contains("running"));
    assert_eq!(worker(&b, &["stop", "w1"]).0, 0);
    assert!(!alive() && record(&b, "w1").phase == Phase::Stopped);
}

#[test]
fn after_a_restart_of_the_server_a_worker_goes_on_in_its_session() {
    let (b, _f) = connected(&[("main", 95), ("zwei", 5), ("drei", 50)]);
    begin(&b, "w1", "lange Arbeit", &[]);
    wait("Sitzung", || record(&b, "w1").session_id.is_some());
    let r = record(&b, "w1");
    // Wie beim Herunterfahren: Aufseher und claude enden hart, niemand räumt auf.
    let pids = [r.supervisor.unwrap().pid.to_string(), r.claude.unwrap().pid.to_string()];
    assert!(std::process::Command::new("kill").arg("-KILL").args(&pids).status().unwrap().success());
    assert!(b.server(&["boot"]).status().unwrap().success());
    wait("wieder da", || b.runs().len() == 2 && record(&b, "w1").phase == Phase::Running);
    assert!(b.runs()[1].windows(2).any(|w| w == ["--resume", "00000000-0000-4000-8000-000000000009"]));
    assert_eq!(record(&b, "w1").owner.shell.as_deref(), Some("d1-A1-1"));
}

#[test]
fn the_folder_of_an_account_stays_while_a_worker_uses_it() {
    let (b, mut f) = connected(&[("main", 95), ("zwei", 5), ("drei", 50)]);
    begin(&b, "w1", "lange Arbeit", &["--account", "zwei"]);
    wait("läuft", || record(&b, "w1").phase == Phase::Running);
    f.send(ToServer::Accounts { accounts: vec![account("main", "eins")] });
    wait("drei weg", || !folder(&b, "drei").exists());
    assert!(folder(&b, "zwei").join(".credentials.json").exists());
}

#[test]
fn limits_belong_to_the_laptop() {
    let (b, _f) = connected(&[]);
    assert!(worker(&b, &["limit"]).1.contains("zugleich 3, je Konto 2"));
    let (code, out) = worker(&b, &["limit", "--max", "9"]);
    assert!(code == 1 && out.contains("vom Laptop"), "{out}");
}

#[test]
fn a_chat_finds_deck_worker_and_the_line_below_its_prompt() {
    let b = server();
    b.play("#!/bin/bash\necho \"$AGENT_DECK_WORKER_HOME|$AGENT_DECK_SHELL|$PATH\" > \"$HOME/umgebung\"\n");
    let _win = b.attach(&b.spec("d1-A1-1", &[]));
    wait("gestartet", || b.home().join("umgebung").exists());
    let env = std::fs::read_to_string(b.home().join("umgebung")).unwrap();
    let bin = PathBuf::from(EXE).parent().unwrap().to_string_lossy().into_owned();
    assert!(env.starts_with(&format!("{}|d1-A1-1|", root(&b).display())) && env.trim().ends_with(&bin), "{env}");
}
