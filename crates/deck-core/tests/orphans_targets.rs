//! Was das Deck an Prozessen geschlossener Chats beendet: Sperrliste, Bäume als ein Ziel,
//! Reihenfolge, Wartezeit und wieder geöffnete Slots.

use deck_core::orphans::model::unix_to_filetime;
use deck_core::orphans::{END_AFTER_S, ProcDetails, ProcRow, Protected, ShellId, Tracker, abandoned, kill_order, protected, roots};

const T0: f64 = 1_800_000_000.0;

fn ft(unix: f64) -> u64 {
    unix_to_filetime(unix)
}

struct Proc {
    pid: u32,
    ppid: u32,
    exe: &'static str,
    started: f64,
    cmd: &'static str,
    session: u32,
}

fn pr(pid: u32, ppid: u32, exe: &'static str, started: f64, cmd: &'static str) -> Proc {
    Proc { pid, ppid, exe, started, cmd, session: 1 }
}

/// Agenten-Shells (Slot, PID, Zeitpunkt des Schließens) und Prozesse darunter, die
/// weiterlaufen. Jede Shell geht zu ihrer Zeit zu (unendlich = bleibt offen).
fn orphaned(shells: &[(&str, u32, f64)], procs: &[Proc]) -> Tracker {
    let mut tr = Tracker::default();
    let rows = |with_shells: bool| -> Vec<ProcRow> {
        let mut v: Vec<ProcRow> = procs.iter().map(|p| ProcRow { pid: p.pid, ppid: p.ppid, exe: p.exe.into(), start: Some(ft(p.started)) }).collect();
        if with_shells {
            v.extend(shells.iter().map(|(_, pid, _)| ProcRow { pid: *pid, ppid: 1, exe: "pwsh.exe".into(), start: Some(ft(T0)) }));
        }
        v
    };
    let ids: Vec<ShellId> = shells.iter().map(|(s, pid, _)| ShellId { slot: (*s).into(), pid: *pid, created: ft(T0) as i64 }).collect();
    let mut details = |pid: u32, _| {
        procs.iter().find(|p| p.pid == pid).map(|p| ProcDetails { cmdline: Some(p.cmd.into()), image: None, session: Some(p.session) })
    };
    tr.observe(T0 + 10.0, &ids, &rows(true), &mut |_, _| None, &mut details);
    // Jede Shell geht zu ihrer Zeit zu; eine Sekunde vorher sieht der Merker noch alle,
    // die dann offen sind (wie im Betrieb, wo er alle 2 s schaut).
    let mut closes: Vec<f64> = shells.iter().map(|(.., c)| *c).filter(|c| c.is_finite()).collect();
    closes.sort_by(f64::total_cmp);
    for c in closes {
        for (at, open_after) in [(c - 1.0, c - 1.0), (c, c)] {
            let open: Vec<usize> = (0..shells.len()).filter(|i| shells[*i].2 > open_after).collect();
            let still: Vec<ShellId> = open.iter().map(|i| ids[*i].clone()).collect();
            let mut r = rows(false);
            r.extend(open.iter().map(|i| ProcRow { pid: shells[*i].1, ppid: 1, exe: "pwsh.exe".into(), start: Some(ft(T0)) }));
            tr.observe(at, &still, &r, &mut |_, _| None, &mut details);
        }
    }
    tr
}

/// Exe, Exe-Pfad, Kommandozeile, Sitzung, erwarteter Grund.
type Case<'a> = (&'a str, Option<&'a str>, Option<&'a str>, Option<u32>, Protected);


#[test]
fn claude_the_deck_docker_consoles_terminal_explorer_and_session_zero_are_never_offered() {
    let cases: [Case; 10] = [
        ("claude.exe", None, None, Some(1), Protected::Claude),
        ("node.exe", None, Some("node C:\\Users\\x\\AppData\\Roaming\\npm\\node_modules\\@anthropic-ai\\claude-code\\cli.js"), Some(1), Protected::Claude),
        ("node.exe", None, Some("node C:\\Users\\x\\.local\\bin\\claude.js --resume"), Some(1), Protected::Claude),
        ("agent-deck.exe", None, None, Some(1), Protected::Deck),
        ("helper.exe", Some("C:\\Users\\x\\AppData\\Local\\claude-agent-deck\\bin\\helper.exe"), None, Some(1), Protected::Deck),
        ("com.docker.backend.exe", None, None, Some(1), Protected::Docker),
        ("conhost.exe", None, None, Some(1), Protected::Console),
        ("WindowsTerminal.exe", None, None, Some(1), Protected::Terminal),
        ("explorer.exe", None, None, Some(1), Protected::Explorer),
        ("node.exe", None, Some("node server.js"), Some(0), Protected::Session0),
    ];
    for (exe, image, cmd, session, why) in cases {
        assert_eq!(protected(1000, exe, image, cmd, session), Some(why), "{exe} {cmd:?}");
    }
    assert_eq!(protected(4, "node.exe", None, None, Some(1)), Some(Protected::System));
    assert_eq!(protected(1000, "csrss.exe", None, None, None), Some(Protected::System));
}

#[test]
fn a_dev_server_whose_command_line_mentions_claudes_temp_folder_is_not_claude() {
    let cmd = "bash -c \"pnpm dev > C:\\Users\\x\\AppData\\Local\\Temp\\claude\\abc\\tasks\\b1.output\"";
    assert_eq!(protected(1000, "bash.exe", None, Some(cmd), Some(1)), None);
    assert_eq!(protected(1000, "node.exe", None, Some("node C:\\repo\\claude-tools\\x.js"), Some(1)), None);
    assert_eq!(protected(1000, "dotnet.exe", None, None, None), None, "unbekannte Sitzung schützt nicht");
}

#[test]
fn a_process_tree_is_one_target_ended_top_down() {
    let pnpm = "node C:\\npm\\node_modules\\pnpm\\bin\\pnpm.cjs nx serve web-ui";
    let procs = [
        pr(101, 100, "claude.exe", T0 + 1.0, "claude"),
        pr(102, 101, "node.exe", T0 + 2.0, pnpm),
        pr(103, 102, "node.exe", T0 + 3.0, "node C:\\repo\\node_modules\\nx\\bin\\nx.js serve"),
        pr(104, 103, "node.exe", T0 + 4.0, "node C:\\repo\\node_modules\\vite\\bin\\vite.js"),
        pr(105, 104, "conhost.exe", T0 + 4.5, "conhost.exe 0x4"),
    ];
    let mut tr = orphaned(&[("A2", 100, T0 + 20.0)], &procs);
    // claude stirbt mit dem Fenster.
    let alive: Vec<ProcRow> = procs[1..].iter().map(|p| ProcRow { pid: p.pid, ppid: p.ppid, exe: p.exe.into(), start: Some(ft(p.started)) }).collect();
    tr.observe(T0 + 21.0, &[], &alive, &mut |_, _| None, &mut |_, _| None);


    let order = kill_order(&tr, (102, ft(T0 + 2.0))).unwrap();
    let pids: Vec<u32> = order.iter().map(|k| k.0).collect();
    assert_eq!(pids, vec![102, 103, 104], "von oben nach unten, ohne conhost und ohne claude");
    assert_eq!(kill_order(&tr, (103, ft(T0 + 3.0))), None, "nur die oberste ist ein Ziel");
    assert_eq!(kill_order(&tr, (102, ft(T0 + 2.5))), None, "andere Startzeit: kein Ziel");
    assert_eq!(roots(&tr), vec![(102, ft(T0 + 2.0))]);
}

#[test]
fn nothing_is_ended_while_the_window_is_open() {
    let procs = [pr(102, 100, "node.exe", T0 + 2.0, "node server.js")];
    let tr = orphaned(&[("A1", 100, f64::INFINITY)], &procs);
    assert!(roots(&tr).is_empty());
    assert!(abandoned(&tr, T0 + 3600.0).is_empty());
    assert_eq!(kill_order(&tr, (102, ft(T0 + 2.0))), None);
}

#[test]
fn a_chat_that_outlives_its_window_keeps_its_processes_until_it_ends() {
    // `/bg`: das Fenster ist zu, der Chat arbeitet weiter und startet Befehle.
    let procs = [
        pr(102, 100, "claude.exe", T0 + 2.0, "claude --resume"),
        pr(103, 102, "bash.exe", T0 + 3.0, "bash -c \"cargo test\""),
        pr(104, 100, "node.exe", T0 + 4.0, "node server.js"),
    ];
    let mut tr = orphaned(&[("A1", 100, T0 + 20.0)], &procs);
    assert!(abandoned(&tr, T0 + 3600.0).is_empty());
    assert_eq!(kill_order(&tr, (103, ft(T0 + 3.0))), None);

    let left = vec![ProcRow { pid: 104, ppid: 100, exe: "node.exe".into(), start: Some(ft(T0 + 4.0)) }];
    tr.observe(T0 + 3601.0, &[], &left, &mut |_, _| None, &mut |_, _| None);
    assert_eq!(abandoned(&tr, T0 + 3601.0), vec![(104, ft(T0 + 4.0))]);
}

#[test]
fn a_worker_started_from_a_chat_keeps_its_commands_after_the_window_closes() {
    let procs = [
        pr(102, 100, "deck-worker.exe", T0 + 2.0, "deck-worker supervise w1"),
        pr(103, 102, "claude.exe", T0 + 3.0, "claude -p"),
        pr(104, 103, "bash.exe", T0 + 4.0, "bash -c \"cargo test\""),
    ];
    let tr = orphaned(&[("A1", 100, T0 + 20.0)], &procs);
    assert!(tr.tracked().all(|t| t.pid != 104), "gehört dem Arbeiter, nicht dem Chat");
    assert!(abandoned(&tr, T0 + 3600.0).is_empty());
}

#[test]
fn a_closed_chats_processes_are_ended_only_after_the_wait() {
    let procs = [pr(201, 200, "node.exe", T0 + 2.0, "node a.js")];
    let tr = orphaned(&[("A1", 200, T0 + 20.0)], &procs);
    assert!(abandoned(&tr, T0 + 20.0 + END_AFTER_S - 1.0).is_empty(), "ein Kontowechsel öffnet den Slot gleich neu");
    assert_eq!(abandoned(&tr, T0 + 20.0 + END_AFTER_S), vec![(201, ft(T0 + 2.0))]);
}

#[test]
fn a_slot_that_runs_again_keeps_the_processes_of_its_earlier_shell() {
    // A1 (Shell 200) ging zu und lebt als Shell 300 weiter (Kontowechsel, Absturz-Fortsetzen).
    let procs = [pr(201, 200, "node.exe", T0 + 2.0, "node a.js")];
    let tr = orphaned(&[("A1", 200, T0 + 20.0), ("A1", 300, f64::INFINITY)], &procs);
    assert_eq!(roots(&tr), vec![(201, ft(T0 + 2.0))]);
    assert!(abandoned(&tr, T0 + 3600.0).is_empty());
}

#[test]
fn the_decks_webview_remembered_before_the_fix_is_never_offered() {
    use deck_core::orphans::{Saved, ShellRecord, Tracked};
    let t = |pid: u32, ppid: u32, exe: &str, s: f64| Tracked {
        pid,
        start: ft(s),
        ppid,
        exe: exe.into(),
        cmdline: None,
        image: None,
        session: Some(1),
        shell_pid: 100,
        shell_start: ft(T0),
        first_seen: T0 + 10.0,
        gone_at: None,
    };
    let saved = Saved {
        saved_at: T0 + 10.0,
        shells: vec![ShellRecord { slot: "A2".into(), pid: 100, start: ft(T0), last_seen: T0 + 10.0, closed_at: Some(T0 + 11.0) }],
        procs: vec![
            t(110, 102, "agent-deck.exe", T0 + 7.0),
            t(111, 110, "msedgewebview2.exe", T0 + 8.0),
            t(112, 111, "msedgewebview2.exe", T0 + 8.5),
            t(103, 102, "node.exe", T0 + 6.0),
        ],
    };
    let tr = Tracker::from_saved(saved);
    assert_eq!(roots(&tr), vec![(103, ft(T0 + 6.0))]);
}

#[test]
fn docker_started_from_a_chat_keeps_the_processes_it_starts_itself() {
    let procs = [
        pr(102, 100, "Docker Desktop.exe", T0 + 2.0, "\"Docker Desktop.exe\""),
        pr(103, 102, "com.docker.backend.exe", T0 + 3.0, "com.docker.backend.exe run"),
        pr(104, 103, "wsl.exe", T0 + 4.0, "wsl.exe -d docker-desktop"),
        pr(105, 100, "node.exe", T0 + 5.0, "node server.js"),
    ];
    let tr = orphaned(&[("A1", 100, T0 + 20.0)], &procs);
    assert_eq!(abandoned(&tr, T0 + 3600.0), vec![(105, ft(T0 + 5.0))], "nur der Server des Chats");
    assert_eq!(kill_order(&tr, (104, ft(T0 + 4.0))), None);
}
