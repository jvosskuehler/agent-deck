//! `deck-server` mit echtem `tmux` und einem gespielten `claude`, in einem eigenen `$HOME`.
#![cfg(unix)]

mod server_support;

use std::io::Write;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use deck_core::remote::launch::{EXIT_BUSY, GitCall, encode};
use deck_core::remote::proto::{SessionTitle, ToDeck, ToServer};
use server_support::*;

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
fn a_title_of_the_deck_lands_where_the_status_line_of_its_session_looks() {
    let b = Box_::new();
    let _win = b.attach(&b.spec("d1-A1-1", &[]));
    let sessions = b.home().join(".local/share/agent-deck/sessions");
    wait("Sitzung", || sessions.join("d1-A1-1/state").exists());
    let mut f = Feed::open(&b, start(&b));
    f.until("Begrüßung", |m| matches!(m, ToDeck::Hello { .. }));
    let title = |t: &str| SessionTitle { session_id: "s1".into(), title: t.into() };
    f.send(ToServer::Titles { titles: [("d1-A1-1".into(), title("Mails: Spam")), ("d1-A9-9".into(), title("x"))].into() });
    let file = sessions.join("d1-A1-1/state/summaries/s1.json");
    wait("Titel", || std::fs::read_to_string(&file).is_ok_and(|t| t.contains("Mails: Spam")));
    assert!(!sessions.join("d1-A9-9").exists(), "eine beendete Sitzung lebt davon nicht auf");
}

#[test]
fn the_status_line_of_a_session_shows_the_tile_as_the_deck_does() {
    let b = Box_::new();
    let _win = b.attach(&b.spec("d1-A1-1", &[]));
    let state = b.home().join(".local/share/agent-deck/sessions/d1-A1-1/state");
    wait("Sitzung", || state.exists());
    let mut f = Feed::open(&b, start(&b));
    f.until("Begrüßung", |m| matches!(m, ToDeck::Hello { .. }));
    let tile = serde_json::json!({"slot": "B7", "ticket": "DEMO-4116", "ticket_source": "branch", "pr": "#347", "pr_source": "chat"});
    f.send(ToServer::Tiles { tiles: [("d1-A1-1".into(), tile)].into() });
    wait("Kachel", || state.join("A1.refs.json").exists());
    let mut c = Command::new(env!("CARGO_BIN_EXE_deck-statusline"));
    c.env("HOME", b.home()).env("AGENT_SLOT", "A1").env("AGENT_DECK_STATE", &state).stdin(Stdio::null());
    let line = String::from_utf8(c.output().unwrap().stdout).unwrap();
    assert!(line.contains("B7 · DEMO-4116 · PR #347"), "{line:?}");
}

/// Das Fenster eines Chats, der aufschreibt, was bei ihm ankommt.
fn listening(b: &Box_) -> (Child, PathBuf) {
    b.play("#!/bin/bash\n[ \"$1\" = auth ] && exit 0\nstty raw -echo; printf '\\e[?2004h\\e[?1003h\\e[?1006h'; touch \"$HOME/ready\"; while IFS= read -r -t 30 -d '' -n 1 c; do printf '%s %q\\n' \"${EPOCHREALTIME//[.,]/}\" \"$c\" >> \"$HOME/keys.txt\"; done\n");
    let win = b.attach(&b.spec("d1-A1-1", &[]));
    wait("Eingabe", || b.home().join("ready").exists());
    // Bis dahin wartet tmux selbst länger, weil Antworten des Terminals ausstehen.
    std::thread::sleep(Duration::from_secs(6));
    (win, b.home().join("keys.txt"))
}

#[test]
fn a_line_that_stalls_inside_a_key_sequence_does_not_turn_it_into_text() {
    let b = Box_::new();
    let (mut win, keys) = listening(&b);
    let mut stdin = win.stdin.take().unwrap();
    for part in ["\x1b[20", "0~Größe\x1b[2", "01~"] {
        stdin.write_all(part.as_bytes()).unwrap();
        stdin.flush().unwrap();
        std::thread::sleep(Duration::from_millis(600));
    }
    let read = || std::fs::read_to_string(&keys).unwrap_or_default();
    wait("Ende des Einfügens", || read().matches('~').count() == 2);
    let at: Vec<u64> = read().lines().filter_map(|l| l.split(' ').next()?.parse().ok()).collect();
    let start = &at[..6];
    assert!(start[5] - start[0] < 300_000, "der Anfang kam zerteilt an: {}", read());
}

#[test]
fn the_window_size_reaches_the_chat_and_a_closed_window_leaves_it_running() {
    let b = Box_::new();
    let (mut win, _) = listening(&b);
    let size = || b.tmux(&["list-clients", "-F", "#{client_width}x#{client_height}"]);
    let tty = std::fs::read_dir("/proc").unwrap().flatten().find_map(|p| {
        let line = std::fs::read(p.path().join("cmdline")).ok()?;
        let here = std::fs::read_link(p.path().join("fd/0")).ok()?;
        let env = std::fs::read(p.path().join("environ")).ok()?;
        let ours = String::from_utf8_lossy(&line).starts_with(EXE) && String::from_utf8_lossy(&env).contains(&*b.home().to_string_lossy());
        (ours && String::from_utf8_lossy(&line).contains("attach")).then_some(here)
    });
    let ok = Command::new("stty").arg("-F").arg(tty.expect("Fenster")).args(["cols", "77", "rows", "19"]).status().unwrap().success();
    assert!(ok);
    wait("neue Größe", || size().trim() == "77x19");
    win.kill().unwrap();
    win.wait().unwrap();
    wait("kein Betrachter", || size().trim().is_empty());
    assert_eq!(b.tmux(&["list-sessions", "-F", "#{session_name}"]).trim(), "d1-A1-1");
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

#[test]
fn the_window_shows_links_and_claude_does_not_notice_tmux() {
    let b = Box_::new();
    b.play("#!/bin/bash\necho \"tmux=[$TMUX$TMUX_PANE] in=[$TERM_PROGRAM]\" > \"$HOME/env.txt\"\nprintf '\\033]8;;https://example.com/x\\033\\\\Doku\\033]8;;\\033\\\\\\n'\nread -r _\n");
    let screen = b.home().join("screen.txt");
    let _win = b.attach_to(&b.spec("d1-A1-1", &[]), std::fs::File::create(&screen).unwrap().into());
    let drawn = || String::from_utf8_lossy(&std::fs::read(&screen).unwrap()).into_owned();
    wait("Link im Fenster", || drawn().contains(";https://example.com/x"));
    assert!(drawn().contains("\x1b[?2026h"), "ganze Bilder statt halber");
    assert_eq!(std::fs::read_to_string(b.home().join("env.txt")).unwrap(), "tmux=[] in=[tmux]\n");
}
