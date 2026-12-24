//! `StateFolder`: derselbe Inhalt wie die einzelnen `read_*`-Funktionen, aber eine
//! unveränderte Datei wird nicht noch einmal geöffnet.

use std::fs::{self, File};
use std::path::Path;
use std::time::{Duration, SystemTime};

use deck_core::paths::save_json;
use deck_core::slot_state::{StateFolder, read_all, read_found_tickets, read_found_worktrees, read_live};
use serde_json::{Value, json};

fn old(path: &Path) -> SystemTime {
    let t = SystemTime::now() - Duration::from_secs(3600);
    File::options().write(true).open(path).unwrap().set_modified(t).unwrap();
    t
}

#[test]
fn it_reads_what_the_single_readers_read() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    save_json(&d.join("A1.json"), &json!({"slot": "A1", "status": "done"})).unwrap();
    save_json(&d.join("B2.json"), &json!({"status": "idle"})).unwrap();
    save_json(&d.join("A1.live.json"), &json!({"model": "Opus"})).unwrap();
    fs::write(d.join("C3.json"), "{halb").unwrap();
    fs::write(d.join("A1.ticket"), "  DEMO-1  \r\nzweite\n").unwrap();
    fs::write(d.join("A2.ticket"), "   \n").unwrap();
    fs::write(d.join("A1.worktree"), "C:/Repos/wt 1\n").unwrap();
    fs::write(d.join("A1.progress"), "{}").unwrap();
    fs::write(d.join("dash.log"), "x").unwrap();

    let mut folder = StateFolder::default();
    for _ in 0..2 {
        let files = folder.read(d);
        assert_eq!(files.states, read_all(d));
        assert_eq!(files.live, read_live(d));
        assert_eq!(files.tickets, read_found_tickets(d));
        assert_eq!(files.worktrees, read_found_worktrees(d));
    }
    assert_eq!(StateFolder::default().read(&d.join("fehlt")), Default::default());
}

#[test]
fn an_unchanged_file_is_not_opened_again() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("A1.json");
    save_json(&file, &json!({"status": "done"})).unwrap();
    let stamp = old(&file);
    let mut folder = StateFolder::default();
    assert_eq!(folder.read(dir.path()).states["A1"]["status"], "done");

    // Gleiche Länge, gleiche Änderungszeit: für den Ordner dieselbe Datei.
    fs::write(&file, fs::read_to_string(&file).unwrap().replace("done", "idle")).unwrap();
    File::options().write(true).open(&file).unwrap().set_modified(stamp).unwrap();
    assert_eq!(folder.read(dir.path()).states["A1"]["status"], "done");

    File::options().write(true).open(&file).unwrap().set_modified(stamp + Duration::from_secs(1)).unwrap();
    assert_eq!(folder.read(dir.path()).states["A1"]["status"], "idle");
}

#[test]
fn changes_in_the_folder_show_at_the_next_read() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    save_json(&d.join("A1.json"), &json!({"status": "done"})).unwrap();
    save_json(&d.join("A2.json"), &json!({"status": "idle"})).unwrap();
    let mut folder = StateFolder::default();
    assert_eq!(folder.read(d).states.len(), 2);

    save_json(&d.join("A1.json"), &json!({"status": "thinking", "prompt": "länger als vorher"})).unwrap();
    fs::remove_file(d.join("A2.json")).unwrap();
    fs::write(d.join("A3.ticket"), "DEMO-3").unwrap();
    let files = folder.read(d);
    assert_eq!(files.states.keys().collect::<Vec<_>>(), ["A1"]);
    assert_eq!(files.states["A1"]["status"], "thinking");
    assert_eq!(files.tickets["A3"], "DEMO-3");
}

#[test]
fn what_the_caller_changes_does_not_stick() {
    let dir = tempfile::tempdir().unwrap();
    save_json(&dir.path().join("A1.json"), &json!({"status": "done"})).unwrap();
    let mut folder = StateFolder::default();
    let mut first = folder.read(dir.path());
    first.states.get_mut("A1").unwrap().insert("status".into(), Value::from("idle"));
    assert_eq!(folder.read(dir.path()).states["A1"]["status"], "done");
}

#[test]
fn a_half_written_file_is_tried_again_and_a_broken_one_is_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    let young = dir.path().join("A1.json");
    let broken = dir.path().join("A2.json");
    fs::write(&young, "{halb").unwrap();
    fs::write(&broken, "{halb").unwrap();
    let young_stamp = fs::metadata(&young).unwrap().modified().unwrap();
    let broken_stamp = old(&broken);
    let mut folder = StateFolder::default();
    assert!(folder.read(dir.path()).states.is_empty());

    // Beide bekommen gültigen Inhalt mit gleicher Länge und gleicher Änderungszeit.
    for (file, stamp) in [(&young, young_stamp), (&broken, broken_stamp)] {
        fs::write(file, "{   }").unwrap();
        File::options().write(true).open(file).unwrap().set_modified(stamp).unwrap();
    }
    let files = folder.read(dir.path());
    assert!(files.states.contains_key("A1"), "eben geschrieben: neu versucht");
    assert!(!files.states.contains_key("A2"), "seit einer Stunde kaputt: nicht noch einmal geöffnet");

    File::options().write(true).open(&broken).unwrap().set_modified(SystemTime::now()).unwrap();
    assert!(folder.read(dir.path()).states.contains_key("A2"));
}

#[test]
fn a_file_changed_just_now_is_read_every_time() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("A1.json");
    save_json(&file, &json!({"status": "running"})).unwrap();
    let stamp = fs::metadata(&file).unwrap().modified().unwrap();
    let mut folder = StateFolder::default();
    assert_eq!(folder.read(dir.path()).states["A1"]["status"], "running");

    // Zweite Meldung im selben Uhrtakt: gleiche Länge, gleiche Änderungszeit.
    fs::write(&file, fs::read_to_string(&file).unwrap().replace("running", "waiting")).unwrap();
    File::options().write(true).open(&file).unwrap().set_modified(stamp).unwrap();
    assert_eq!(folder.read(dir.path()).states["A1"]["status"], "waiting");
}

#[test]
fn a_week_old_report_counts_only_while_its_shell_is_known() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let week = SystemTime::now() - Duration::from_secs(8 * 86_400);
    for slot in ["A1", "A2"] {
        for name in [format!("{slot}.json"), format!("{slot}.live.json")] {
            save_json(&d.join(&name), &json!({"status": "idle"})).unwrap();
            File::options().write(true).open(d.join(&name)).unwrap().set_modified(week).unwrap();
        }
    }
    fs::write(d.join("A1.wtpid"), "{}").unwrap();
    let files = StateFolder::default().read(d);
    assert_eq!(files.states.keys().collect::<Vec<_>>(), ["A1"], "eine Woche untätig, aber noch offen");
    assert_eq!(files.live.keys().collect::<Vec<_>>(), ["A1"]);
    assert!(d.join("A2.json").is_file(), "gelöscht wird nichts");
}
