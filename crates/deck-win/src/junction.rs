//! Junctions (Verzeichnis-Verknüpfungen) anlegen, lesen, umhängen und Verknüpfungen erkennen.
//!
//! Ein weiteres Claude-Konto ist ein Ordner, dessen Unterordner auf die des Hauptkontos
//! zeigen (`deck_services::account_dirs`). Eine Junction braucht dafür, anders als ein
//! symbolischer Link, weder Administratorrechte noch den Entwicklermodus. Rusts
//! Standardbibliothek kann sie nicht anlegen, darum hier über `FSCTL_SET_REPARSE_POINT`.
//! Ein Arbeiter ohne Fenster (`deck-worker`) wechselt das Konto, indem er seine
//! Slot-Junction auf einen anderen Kontoordner umhängt ([`retarget`]).
//!
//! Reine Dateiarbeit in dem Ordner, den der Aufrufer nennt: kein Fenster, kein Prozess,
//! darum ohne das Schutzgitter aus [`crate::guard`].

use std::fs;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::MetadataExt;
use std::path::Path;

use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::core::PCWSTR;

use crate::types::{Error, Result};

const FSCTL_SET_REPARSE_POINT: u32 = 0x0009_00A4;
const FSCTL_GET_REPARSE_POINT: u32 = 0x0009_00A8;
const IO_REPARSE_TAG_MOUNT_POINT: u32 = 0xA000_0003;
const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
/// Kopf des Puffers bis zu den Daten (Tag, Länge, Reserve) bzw. bis zum Pfad (vier Felder).
const HEADER: usize = 8;
const PATH_FIELDS: usize = 8;
/// Größter Puffer, den Windows für einen Reparse Point annimmt.
const MAX_REPARSE: usize = 16 * 1024;

/// Was an einem Pfad liegt, ohne einer Verknüpfung zu folgen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Entry {
    Missing,
    File,
    Dir,
    /// Verknüpfung auf einen Ordner (Junction oder Verzeichnis-Symlink): mit
    /// `remove_dir` entfernt man nur sie, nie ihr Ziel.
    DirLink,
    /// Verknüpfung auf eine Datei (symbolischer Link): mit `remove_file` entfernen.
    FileLink,
}

/// Was liegt an `path`? Gefragt wird der Eintrag selbst (`symlink_metadata`), und jede
/// Art von Reparse Point zählt als Verknüpfung, nicht nur die, die Rust `is_symlink` nennt.
pub fn entry(path: &Path) -> Entry {
    let Ok(meta) = fs::symlink_metadata(path) else { return Entry::Missing };
    let attrs = meta.file_attributes();
    match (attrs & FILE_ATTRIBUTE_REPARSE_POINT != 0, attrs & FILE_ATTRIBUTE_DIRECTORY != 0) {
        (true, true) => Entry::DirLink,
        (true, false) => Entry::FileLink,
        (false, true) => Entry::Dir,
        (false, false) => Entry::File,
    }
}

fn wide(s: &std::ffi::OsStr) -> Vec<u16> {
    s.encode_wide().collect()
}

/// Der Puffer für `FSCTL_SET_REPARSE_POINT`: Ziel einmal als NT-Pfad (`\??\C:\…`), einmal
/// zum Anzeigen, beide mit Null am Ende.
fn reparse_buffer(target: &Path) -> Result<Vec<u8>> {
    let shown = target.as_os_str().to_string_lossy();
    let shown = shown.strip_prefix(r"\\?\").unwrap_or(&shown).trim_end_matches('\\').to_string();
    let absolute = shown.len() >= 3 && shown.as_bytes()[1] == b':' && shown.as_bytes()[2] == b'\\';
    if !absolute {
        return Err(Error::Rejected(format!("Ziel einer Junction muss ein Laufwerkspfad sein: {shown}")));
    }
    let print: Vec<u16> = wide(std::ffi::OsStr::new(&shown));
    let subst: Vec<u16> = wide(std::ffi::OsStr::new(&format!(r"\??\{shown}")));
    let (subst_len, print_len) = (subst.len() * 2, print.len() * 2);
    let data_len = PATH_FIELDS + subst_len + 2 + print_len + 2;
    if HEADER + data_len > MAX_REPARSE {
        return Err(Error::Rejected("Ziel einer Junction ist zu lang".into()));
    }
    let mut buf = Vec::with_capacity(HEADER + data_len);
    buf.extend(IO_REPARSE_TAG_MOUNT_POINT.to_le_bytes());
    buf.extend((data_len as u16).to_le_bytes());
    buf.extend(0u16.to_le_bytes());
    for field in [0, subst_len, subst_len + 2, print_len] {
        buf.extend((field as u16).to_le_bytes());
    }
    for unit in subst.iter().chain(Some(&0)).chain(print.iter()).chain(Some(&0)) {
        buf.extend(unit.to_le_bytes());
    }
    Ok(buf)
}

/// Die Junction `link` anlegen, die auf den Ordner `target` zeigt (absoluter Pfad auf
/// einem Laufwerk). `link` darf es noch nicht geben. Scheitert das Setzen, bleibt kein
/// leerer Ordner zurück.
pub fn create(link: &Path, target: &Path) -> Result<()> {
    let buf = reparse_buffer(target)?;
    fs::create_dir(link).map_err(|e| Error::Rejected(format!("Ordner für die Junction nicht angelegt: {e}")))?;
    let set = set_reparse(link, &buf);
    if set.is_err() {
        let _ = fs::remove_dir(link);
    }
    set
}

/// Wohin die Junction `link` zeigt; `None`, wenn dort keine Junction liegt.
pub fn target(link: &Path) -> Option<std::path::PathBuf> {
    if entry(link) != Entry::DirLink {
        return None;
    }
    let mut buf = vec![0u8; MAX_REPARSE];
    let mut got = 0u32;
    let handle = open_link(link, GENERIC_READ.0).ok()?;
    // SAFETY: Handle offen, Puffer lebt über den Aufruf und ist so groß wie angegeben.
    let read = unsafe {
        let done = DeviceIoControl(handle, FSCTL_GET_REPARSE_POINT, None, 0, Some(buf.as_mut_ptr().cast()), buf.len() as u32, Some(&mut got), None);
        let _ = CloseHandle(handle);
        done
    };
    read.ok()?;
    parse_mount_point(&buf[..got as usize])
}

fn parse_mount_point(buf: &[u8]) -> Option<std::path::PathBuf> {
    let u16_at = |i: usize| buf.get(i..i + 2).map(|b| u16::from_le_bytes([b[0], b[1]]) as usize);
    let tag = u32::from_le_bytes(buf.get(0..4)?.try_into().ok()?);
    if tag != IO_REPARSE_TAG_MOUNT_POINT {
        return None;
    }
    let text = |offset: usize, len: usize| {
        let start = HEADER + PATH_FIELDS + offset;
        let units: Vec<u16> = buf.get(start..start + len)?.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
        Some(String::from_utf16_lossy(&units))
    };
    let print = text(u16_at(HEADER + 4)?, u16_at(HEADER + 6)?).filter(|p| !p.is_empty());
    let shown = match print {
        Some(p) => p,
        None => text(u16_at(HEADER)?, u16_at(HEADER + 2)?)?.trim_start_matches(r"\??\").to_string(),
    };
    Some(std::path::PathBuf::from(shown))
}

/// Die vorhandene Junction `link` auf den Ordner `new_target` umhängen. Der Reparse Point
/// wird an Ort und Stelle überschrieben: die Junction fehlt dabei keinen Augenblick, ein
/// laufender Prozess sieht vorher das alte und danach das neue Ziel.
pub fn retarget(link: &Path, new_target: &Path) -> Result<()> {
    if entry(link) != Entry::DirLink || target(link).is_none() {
        return Err(Error::Rejected(format!("keine Junction: {}", link.display())));
    }
    if !new_target.is_dir() {
        return Err(Error::Rejected(format!("Ziel ist kein Ordner: {}", new_target.display())));
    }
    set_reparse(link, &reparse_buffer(new_target)?)
}

fn open_link(link: &Path, access: u32) -> Result<HANDLE> {
    let name: Vec<u16> = link.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: `name` ist nullterminiert und lebt über den Aufruf.
    unsafe {
        CreateFileW(
            PCWSTR(name.as_ptr()),
            access,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS,
            None,
        )
        .map_err(|e| Error::win("CreateFileW", e))
    }
}

fn set_reparse(link: &Path, buf: &[u8]) -> Result<()> {
    let handle = open_link(link, GENERIC_WRITE.0)?;
    // SAFETY: Handle offen und wird hier geschlossen; `buf` wird nur gelesen.
    unsafe {
        let done = DeviceIoControl(handle, FSCTL_SET_REPARSE_POINT, Some(buf.as_ptr().cast()), buf.len() as u32, None, 0, None, None);
        let _ = CloseHandle(handle);
        done.map_err(|e| Error::win("FSCTL_SET_REPARSE_POINT", e))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_junction_shows_the_target_and_removing_it_leaves_the_target_alone() {
        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("ziel mit ß");
        fs::create_dir_all(&target).unwrap();
        fs::write(target.join("marke.txt"), "bleibt").unwrap();
        let link = tmp.path().join("verweis");

        create(&link, &target).unwrap();
        assert_eq!(entry(&link), Entry::DirLink);
        assert_eq!(entry(&target), Entry::Dir);
        assert_eq!(fs::read_to_string(link.join("marke.txt")).unwrap(), "bleibt", "durch die Junction gelesen");
        fs::write(link.join("neu.txt"), "x").unwrap();
        assert!(target.join("neu.txt").is_file(), "durch die Junction geschrieben");

        fs::remove_dir(&link).unwrap();
        assert_eq!(entry(&link), Entry::Missing);
        assert_eq!(fs::read_to_string(target.join("marke.txt")).unwrap(), "bleibt");
    }

    #[test]
    fn a_relative_target_or_an_existing_link_is_refused_without_leftovers() {
        let tmp = tempfile::tempdir().unwrap();
        let link = tmp.path().join("verweis");
        assert!(create(&link, Path::new("relativ")).is_err());
        assert_eq!(entry(&link), Entry::Missing);
        fs::create_dir(&link).unwrap();
        assert!(create(&link, tmp.path()).is_err(), "es gibt den Ordner schon");
        assert_eq!(entry(&link), Entry::Dir, "der vorhandene Ordner bleibt");
        assert_eq!(entry(&tmp.path().join("fehlt")), Entry::Missing);
        fs::write(tmp.path().join("datei"), "x").unwrap();
        assert_eq!(entry(&tmp.path().join("datei")), Entry::File);
    }

    #[test]
    fn a_retargeted_junction_shows_the_new_folder_and_both_folders_stay_intact() {
        let tmp = tempfile::tempdir().unwrap();
        let (one, two) = (tmp.path().join("eins ä"), tmp.path().join("zwei"));
        fs::create_dir_all(&one).unwrap();
        fs::create_dir_all(&two).unwrap();
        fs::write(one.join("a.txt"), "1").unwrap();
        fs::write(two.join("b.txt"), "2").unwrap();
        let link = tmp.path().join("slot");
        create(&link, &one).unwrap();
        assert_eq!(target(&link).as_deref(), Some(one.as_path()));

        retarget(&link, &two).unwrap();
        assert_eq!(target(&link).as_deref(), Some(two.as_path()));
        assert_eq!(fs::read_to_string(link.join("b.txt")).unwrap(), "2");
        assert!(!link.join("a.txt").exists());

        fs::remove_dir(&link).unwrap();
        assert!(one.join("a.txt").is_file() && two.join("b.txt").is_file());
    }

    #[test]
    fn only_a_junction_onto_an_existing_folder_can_be_retargeted() {
        let tmp = tempfile::tempdir().unwrap();
        let plain = tmp.path().join("ordner");
        fs::create_dir(&plain).unwrap();
        assert_eq!(target(&plain), None);
        assert!(retarget(&plain, tmp.path()).is_err(), "ein echter Ordner wird nie umgehängt");
        assert_eq!(target(&tmp.path().join("fehlt")), None);
        let link = tmp.path().join("slot");
        create(&link, &plain).unwrap();
        assert!(retarget(&link, &tmp.path().join("fehlt")).is_err());
        assert_eq!(target(&link).as_deref(), Some(plain.as_path()), "nach dem Fehlschlag gilt das alte Ziel");
    }
}
