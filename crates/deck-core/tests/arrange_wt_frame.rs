//! Fenster kacheln (Python `test_domain_arrange.py`), Windows Terminal als Host
//! (`test_domain_wt.py`).

use deck_core::arrange as ar;
use deck_core::wt::{self, Step};
use serde_json::json;


#[test]
fn tiles_share_the_area_in_as_few_rows_as_possible_without_gaps() {
    assert_eq!(ar::tile_grid(3, (0, 0, 1200, 800), 4), [(0, 0, 400, 800), (400, 0, 400, 800), (800, 0, 400, 800)]);
    let five = ar::tile_grid(5, (0, 0, 1200, 800), 4);
    assert!(five.iter().all(|(_, _, w, h)| (*w, *h) == (400, 400)));
    assert_eq!(five.iter().map(|(x, y, _, _)| (*x, *y)).collect::<Vec<_>>(), [(0, 0), (400, 0), (800, 0), (0, 400), (400, 400)]);
    let area = (3840, 0, 3840 + 2561, 1397);
    let k = ar::tile_grid(3, area, 4);
    for pair in k.windows(2) {
        assert_eq!(pair[0].0 + pair[0].2, pair[1].0);
    }
    assert_eq!(k[2].0 + k[2].2, area.2);
    assert_eq!(ar::tile_grid(1, (10, 20, 110, 220), 4), [(10, 20, 100, 200)]);
    assert!(ar::tile_grid(0, (0, 0, 100, 100), 4).is_empty());
}

#[test]
fn columns_depend_on_width_and_scaling() {
    assert_eq!(ar::max_cols_for(3840, 1.5), 4);
    assert_eq!(ar::max_cols_for(2560, 1.0), 4);
    assert_eq!(ar::max_cols_for(1920, 1.0), 3);
    assert_eq!(ar::max_cols_for(1920, 1.25), 2);
    assert_eq!(ar::max_cols_for(800, 2.0), 1);
    assert_eq!(ar::max_cols_for(10_000, 1.0), ar::MAX_COLS);
}

#[test]
fn a_new_slot_takes_the_highest_index_plus_one() {
    assert_eq!(wt::next_slot("A", &["A1", "A3", "B7"]), "A4");
    assert_eq!(wt::next_slot::<&str>("A", &[]), "A1");
    assert_eq!(wt::next_slot("a", &["A2"]), "A3");
    assert_eq!(wt::slots_of("A", &["A10", "A2", "B1", "x", "A"]), ["A2", "A10"]);
}

#[test]
fn the_flag_line_is_split_like_a_shell_would() {
    assert_eq!(wt::claude_argv(None, Some(r#"--resume "abc" --model "opus[1m]""#)).unwrap(), ["--resume", "abc", "--model", "opus[1m]"]);
    assert_eq!(wt::claude_argv(Some("opus"), None).unwrap(), ["--model", "opus"]);
    assert!(wt::claude_argv(None, None).unwrap().is_empty());
    assert_eq!(wt::claude_argv(Some("opus"), Some("  ")).unwrap(), ["--model", "opus"]);
    assert_eq!(wt::shlex_split(r#"a"b c"d 'x\y' "q\"z" "" e\ f"#).unwrap(), ["ab cd", r"x\y", "q\"z", "", "e f"]);
    assert!(wt::shlex_split("\"offen").is_err());
}

#[test]
fn the_launch_spec_survives_wt_and_powershell() {
    let spec = wt::launch_spec("A1", r"C:\Users\Müßig\state", &["--model".into(), "opus[1m]".into()]);
    assert!(!spec.contains(';') && !spec.contains('"') && !spec.contains(' '));
    assert_eq!(wt::decode_spec(&spec), Some(json!({"slot": "A1", "state": r"C:\Users\Müßig\state", "args": ["--model", "opus[1m]"]})));
}

#[test]
fn every_agent_gets_its_own_window() {
    for slot in ["A1", "A2"] {
        let argv = wt::wt_argv("wt.exe", slot, r"C:\r", "pwsh.exe", "s.ps1", "SPEC", Some(wt::PROFILE), None, None);
        assert_eq!(argv[..5], ["wt.exe", "-w", &format!("deck-{slot}"), "--focus", "new-tab"]);
        assert!(!argv.iter().any(|a| a == "split-pane"));
        let after = |flag: &str| argv[argv.iter().position(|a| a == flag).unwrap() + 1].clone();
        assert_eq!(after("--title"), slot);
        assert_eq!(after("-d"), r"C:\r");
        assert_eq!(after("-p"), wt::PROFILE);
        assert_eq!(argv[argv.len() - 2..], ["-Spec", "SPEC"]);
    }
    assert!(!wt::wt_argv("wt.exe", "A1", "C:\\", "pwsh.exe", "s", "S", None, None, None).iter().any(|a| a == "-p"));
}

#[test]
fn a_fixed_light_or_dark_names_the_scheme_only_for_this_window() {
    let argv = wt::wt_argv("wt.exe", "A1", "C:/r", "pwsh.exe", "s.ps1", "SPEC", Some(wt::PROFILE), Some(wt::SCHEME_DARK), None);
    let at = argv.iter().position(|a| a == "--colorScheme").expect("--colorScheme");
    assert_eq!(argv[at + 1], wt::SCHEME_DARK);
    assert!(at > argv.iter().position(|a| a == "new-tab").unwrap(), "gehört zum Tab, nicht zum Fenster");
    let follow = wt::wt_argv("wt.exe", "A1", "C:/r", "pwsh.exe", "s.ps1", "SPEC", Some(wt::PROFILE), None, None);
    assert!(!follow.iter().any(|a| a == "--colorScheme"), "System: das Profil wählt selbst");
}

#[test]
fn a_new_window_opens_where_its_tile_will_be() {
    // Gemessen an WT 1.24 bei 150 % im Fokus-Modus: 80 × 20 Zeichen = 1174 × 587,
    // 120 × 40 = 1734 × 1147.
    let cell = (14.0 / 1.5, 28.0 / 1.5);
    let s = wt::spot((-1920, 0, 1174, 587), 1.5, cell);
    assert_eq!(s, wt::Spot { x: -1920, y: 0, cols: 80, rows: 20 });
    assert_eq!(wt::spot((0, 0, 1187, 614), 1.5, cell).cols, 80, "ein angebrochenes Zeichen zählt nicht");
    let argv = wt::wt_argv("wt.exe", "A2", r"C:\r", "pwsh.exe", "s.ps1", "SPEC", None, None, Some(&s));
    assert_eq!(argv[..7], ["wt.exe", "-w", "deck-A2", "--focus", "--pos=-1920,0", "--size=80,20", "new-tab"]);
}

#[test]
fn the_cell_size_is_learned_from_a_window_that_opened_untouched() {
    let asked = wt::Spot { x: 0, y: 0, cols: 120, rows: 40 };
    let (cw, ch) = wt::learn_cell(&asked, (1734, 1147), 1.5).unwrap();
    assert!((cw - 14.0 / 1.5).abs() < 1e-9 && (ch - 28.0 / 1.5).abs() < 1e-9);
    // Ohne Messung lieber zu klein als zu groß.
    let guess = wt::spot((0, 0, 1734, 1147), 1.5, wt::CELL_DIP_DEFAULT);
    assert!(guess.cols <= 120 && guess.rows <= 40);
    // Schon in die Kachel gezogen oder eingepasst: keine Schrift, nichts lernen.
    assert_eq!(wt::learn_cell(&asked, (300, 200), 1.5), None);
    assert_eq!(wt::learn_cell(&asked, (9000, 1147), 1.5), None);
    let half = wt::Spot { x: 0, y: 0, cols: 120, rows: 20 };
    assert_eq!(wt::learn_cell(&half, (1734, 1147), 1.5), None, "doppelt so hoch gezogen");
    assert!(!wt::plausible_cell((7.48, 36.99)) && wt::plausible_cell((9.24, 19.0)));
}

#[test]
fn a_report_from_before_the_shell_started_belongs_to_the_predecessor() {
    // 2026-11-11 12:00:00 UTC als FILETIME und als Unix-Zeit.
    let start = wt::filetime_unix(134_073_504_000_000_000);
    assert_eq!(start, 1_762_876_800.0);
    assert!(wt::inherited(Some(start - 3600.0), start), "der Vorgänger meldete vor einer Stunde");
    assert!(!wt::inherited(Some(start + 4.0), start), "der erste Hook der neuen Session");
    assert!(!wt::inherited(Some(start - 0.5), start), "innerhalb der Ungenauigkeit der Startzeit");
    assert!(!wt::inherited(None, start), "ohne Zeitstempel nichts wegwerfen");
}

#[test]
fn the_window_title_is_the_slot_of_the_active_pane() {
    assert_eq!(wt::slot_from_title(Some("A3")).as_deref(), Some("A3"));
    assert_eq!(wt::slot_from_title(Some(" b12 ")).as_deref(), Some("B12"));
    assert_eq!(wt::slot_from_title(Some("✳ Claude Code")), None);
    assert_eq!(wt::slot_from_title(Some("")), None);
    assert_eq!(wt::slot_from_title(None), None);
}

#[test]
fn a_pid_file_is_believed_only_when_complete_and_start_times_may_differ_slightly() {
    assert_eq!(wt::parse_pidfile(&json!({"pid": 5, "created": 7, "slot": "A1"})), Some((5, 7)));
    assert_eq!(wt::parse_pidfile(&json!({"pid": 0, "created": 7})), None);
    assert_eq!(wt::parse_pidfile(&json!({"pid": 5})), None);
    assert_eq!(wt::parse_pidfile(&json!({"pid": "x", "created": 1})), None);
    assert_eq!(wt::parse_pidfile(&json!(null)), None);
    let t = 133_000_000_000_000_000_i64;
    assert!(wt::same_start(t, t + 5_000_000));
    assert!(!wt::same_start(t, t + 20_000_000));
}

#[test]
fn a_long_prompt_arrives_as_paste_with_its_own_enter_and_keys_repeat_with_pauses() {
    assert_eq!(wt::send_steps("hi", true, true), [
        Step::Text("\x1b[200~hi\x1b[201~".into()), Step::Sleep(wt::SUBMIT_ENTER_DELAY_S), Step::Text("\r".into())]);
    assert_eq!(wt::send_steps("/model opus", true, false), [Step::Text("/model opus\r".into())]);
    assert_eq!(wt::send_steps("x", false, false), [Step::Text("x".into())]);
    assert_eq!(wt::key_steps("shift-tab", 2), [
        Step::Text("\x1b[Z".into()), Step::Sleep(wt::KEY_REPEAT_DELAY_S), Step::Text("\x1b[Z".into())]);
    assert_eq!(wt::key_steps("esc", 1), [Step::Text("\x1b".into())]);
    assert_eq!(wt::key_steps("q", 0), [Step::Text("q".into())]);
}

fn named(wins: &[(&str, ar::Rect)]) -> Vec<(String, ar::Rect)> {
    wins.iter().map(|(n, r)| (n.to_string(), *r)).collect()
}

#[test]
fn screen_rows_follow_the_windows_top_to_bottom_left_to_right() {
    // Zweimal drei, gemeldet in wilder Reihenfolge.
    let wins = named(&[
        ("A6", (2560, 720, 1280, 720)),
        ("A1", (0, 0, 1280, 720)),
        ("A5", (1280, 720, 1280, 720)),
        ("A3", (2560, 0, 1280, 720)),
        ("A4", (0, 720, 1280, 720)),
        ("A2", (1280, 0, 1280, 720)),
    ]);
    assert_eq!(ar::screen_rows(&wins), [vec!["A1", "A2", "A3"], vec!["A4", "A5", "A6"]]);
}

#[test]
fn screen_rows_match_the_tile_grid_for_seven_windows() {
    let grid = ar::tile_grid(7, (0, 0, 3840, 2100), 4);
    let names = ["G", "F", "E", "D", "C", "B", "A"];
    let wins: Vec<(String, ar::Rect)> = names.iter().zip(grid).map(|(n, r)| (n.to_string(), r)).collect();
    assert_eq!(ar::screen_rows(&wins), [vec!["G", "F", "E", "D"], vec!["C", "B", "A"]]);
}

#[test]
fn slightly_offset_windows_stay_in_one_row_and_a_lower_one_opens_the_next() {
    let wins = named(&[
        ("rechts", (2000, 30, 1000, 900)),
        ("links", (0, 0, 1000, 900)),
        ("unten", (500, 800, 1000, 900)),
    ]);
    assert_eq!(ar::screen_rows(&wins), [vec!["links", "rechts"], vec!["unten"]]);
}

#[test]
fn screen_rows_of_nothing_and_of_a_degenerate_window() {
    assert!(ar::screen_rows(&[]).is_empty());
    let wins = named(&[("a", (0, 0, 0, 0)), ("b", (10, 0, 0, 0))]);
    assert_eq!(ar::screen_rows(&wins).concat(), ["a", "b"]);
}

#[test]
fn grid_order_keeps_a_tidy_layout_and_sorts_a_pile_by_number() {
    let w = |n: &str, r: ar::Rect| (n.to_string(), r);
    // Sauber nebeneinander (Snap mit 2 px Überlappung): so, wie sie liegen.
    let tidy = [w("B20", (0, 0, 962, 1000)), w("B5", (960, 0, 960, 1000))];
    assert_eq!(ar::grid_order(&tidy), ["B20", "B5"]);
    // Übereinander geschoben (Monitor weg): nach Nummer, B5 vor B14.
    let pile = [w("B20", (0, 0, 1200, 800)), w("B14", (300, 100, 1200, 800)), w("B5", (100, 50, 1200, 800))];
    assert_eq!(ar::grid_order(&pile), ["B5", "B14", "B20"]);
}
