//! Atomares Schreiben: eine Umsetzung für alle Schichten (`deck_core::paths`).

use std::fs;

use deck_core::paths::{atomic_write, atomic_write_with};

#[test]
fn a_write_replaces_the_file_and_leaves_no_temporary_file_behind() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sub").join("x.json");
    atomic_write(&path, b"alt").unwrap();
    atomic_write_with(&path, b"neu", ".deck-tmp").unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"neu");
    let names: Vec<String> =
        fs::read_dir(path.parent().unwrap()).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(names, ["x.json"]);
}

#[test]
fn a_failed_replace_cleans_up_its_temporary_file() {
    let dir = tempfile::tempdir().unwrap();
    // Ein Ordner am Zielort: das Ersetzen scheitert, die Zwischendatei muss weg.
    let path = dir.path().join("ziel");
    fs::create_dir_all(path.join("inhalt")).unwrap();
    assert!(atomic_write_with(&path, b"x", ".deck-tmp").is_err());
    assert!(!dir.path().join("ziel.deck-tmp").exists());
}

#[cfg(windows)]
#[test]
fn a_linked_file_is_written_through_and_stays_a_link() {
    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().join("real.json");
    let link = dir.path().join("link.json");
    std::fs::write(&real, b"alt").unwrap();
    // Ohne Entwicklermodus darf der Test keinen Link anlegen: dann gibt es nichts zu prüfen.
    if std::os::windows::fs::symlink_file(&real, &link).is_err() {
        return;
    }
    atomic_write(&link, b"neu").unwrap();
    assert_eq!(std::fs::read(&real).unwrap(), b"neu");
    assert!(std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
}

#[test]
fn several_writers_of_one_file_all_get_through_and_leave_nothing_behind() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("A1.json");
    let failed: usize = std::thread::scope(|s| {
        let writers: Vec<_> = (0..4).map(|n| s.spawn({
            let path = &path;
            move || (0..50).filter(|_| atomic_write(path, format!("{n}").as_bytes()).is_err()).count()
        })).collect();
        writers.into_iter().map(|w| w.join().unwrap()).sum()
    });
    assert_eq!(failed, 0);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1, "keine Zwischendatei bleibt liegen");
}
