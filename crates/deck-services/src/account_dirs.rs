//! Der Konfigurationsordner eines weiteren Claude-Kontos: anlegen, nachpflegen, entfernen.
//!
//! Claude Code hält je Ordner (`CLAUDE_CONFIG_DIR`) eine Anmeldung. Ein weiteres Konto
//! bekommt darum einen eigenen Ordner, dessen Einträge auf die des Hauptkontos zeigen:
//! Ordner als Junction, Dateien als symbolischer Link (ohne Entwicklermodus als harter
//! Link, zuletzt als Kopie). So teilen alle Konten Einstellungen, Hooks, Skills, Plugins
//! und Transcripts; eigen bleiben nur die Anmeldung (`.credentials.json`), `.claude.json`
//! und was Claude Code sonst je Konto schreibt.
//!
//! **Verknüpft wird nach einer festen Liste ([`LINK_DIRS`], [`LINK_FILES`]), nie „alles
//! außer“:** ein neuer Eintrag von Claude Code, der zur Anmeldung gehört, bliebe sonst
//! unbemerkt geteilt.
//!
//! **Entfernen folgt nie einer Verknüpfung.** Ein rekursives Löschen durch eine Junction
//! leerte den Ordner des Hauptkontos. [`remove_in`] nimmt jede Verknüpfung selbst weg
//! (`remove_dir` bzw. `remove_file` auf dem Eintrag) und löscht nur, was dem Konto gehört;
//! und nur in einem Ordner, den [`create_in`] angelegt hat ([`MARKER`]).

use std::fs;
use std::io;
use std::path::Path;

use deck_win::junction::{self, Entry};
use serde_json::Value;

use crate::guard;

/// Ordner, die ein weiteres Konto mit dem Hauptkonto teilt.
pub const LINK_DIRS: [&str; 19] = [
    "projects", "hooks", "scripts", "skills", "plugins", "themes", "file-history", "sessions", "session-env", "shell-snapshots",
    "paste-cache", "ide", "jobs", "downloads", "backups", "agents", "commands", "todos", "output-styles",
];
/// Dateien, die es teilt.
pub const LINK_FILES: [&str; 4] = ["settings.json", "keybindings.json", "history.jsonl", "agent-deck-wt.settings.json"];
/// Wird nicht verknüpft, sondern importiert: Claude Code lädt `~/.claude/CLAUDE.md` unter
/// `CLAUDE_CONFIG_DIR` nicht mehr und warnt, solange die Datei des Kontos sie nicht importiert.
pub const MEMORY_FILE: &str = "CLAUDE.md";
/// Liegt in jedem Ordner, den das Deck als Konto angelegt hat. Ohne sie entfernt das Deck
/// nichts: ein verschriebener Pfad in den Einstellungen soll keinen fremden Ordner leeren.
pub const MARKER: &str = ".agent-deck-account";
pub const CREDENTIALS: &str = ".credentials.json";
pub const CLAUDE_JSON: &str = ".claude.json";

/// Wie ein Eintrag verknüpft wurde.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkKind {
    Junction,
    DirSymlink,
    FileSymlink,
    HardLink,
    /// Eine eigene Datei, die die des Hauptkontos per `@` importiert.
    Import,
    /// Weder Link noch harter Link ging: die Datei ist ab jetzt eine eigene Kopie.
    Copy,
}

impl LinkKind {
    fn word(self) -> &'static str {
        match self {
            LinkKind::Junction => "Junction",
            LinkKind::DirSymlink => "Verzeichnis-Symlink",
            LinkKind::FileSymlink => "Symlink",
            LinkKind::HardLink => "harter Link",
            LinkKind::Import => "Import",
            LinkKind::Copy => "Kopie",
        }
    }
}

/// Was ein Lauf verknüpft hat und was nicht ging.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LinkReport {
    pub linked: Vec<(String, LinkKind)>,
    /// Eintrag und Grund.
    pub failed: Vec<(String, String)>,
}

impl LinkReport {
    /// Eine Zeile fürs Protokoll, `None` = nichts getan. Nennt je Eintrag die Art: an ihr
    /// sieht man, ob ein Rechner ohne Entwicklermodus auf Kopien ausgewichen ist.
    pub fn summary(&self) -> Option<String> {
        if self.linked.is_empty() && self.failed.is_empty() {
            return None;
        }
        let linked: Vec<String> = self.linked.iter().map(|(n, k)| format!("{n} ({})", k.word())).collect();
        let failed: Vec<String> = self.failed.iter().map(|(n, why)| format!("{n} ({why})")).collect();
        let mut parts = Vec::new();
        if !linked.is_empty() {
            parts.push(format!("verknüpft: {}", linked.join(", ")));
        }
        if !failed.is_empty() {
            parts.push(format!("nicht verknüpft: {}", failed.join(", ")));
        }
        Some(parts.join("; "))
    }
}

/// Anmeldestand eines Kontos.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SignIn {
    pub signed_in: bool,
    /// E-Mail aus `.claude.json` (`oauthAccount.emailAddress`), klein.
    pub mail: Option<String>,
}

fn link_dir(target: &Path, link: &Path) -> Result<LinkKind, String> {
    match junction::create(link, target) {
        Ok(()) => Ok(LinkKind::Junction),
        Err(first) => std::os::windows::fs::symlink_dir(target, link).map(|()| LinkKind::DirSymlink).map_err(|e| format!("{first}; Symlink: {e}")),
    }
}

fn link_file(target: &Path, link: &Path) -> Result<LinkKind, String> {
    if std::os::windows::fs::symlink_file(target, link).is_ok() {
        return Ok(LinkKind::FileSymlink);
    }
    if fs::hard_link(target, link).is_ok() {
        return Ok(LinkKind::HardLink);
    }
    fs::copy(target, link).map(|_| LinkKind::Copy).map_err(|e| e.to_string())
}

/// Die Importzeile auf die `CLAUDE.md` des Hauptkontos; liegt es am üblichen Ort, in der
/// Form, die Claude Code in seiner Warnung selbst vorschlägt.
pub fn memory_import(main: &Path, home: &Path) -> String {
    let target = if main == home.join(".claude") {
        format!("~/.claude/{MEMORY_FILE}")
    } else {
        main.join(MEMORY_FILE).to_string_lossy().replace('\\', "/")
    };
    format!("@{target}\n")
}

/// Die `CLAUDE.md` des Kontos als Import anlegen. Ein symbolischer Link aus älteren
/// Fassungen wird ersetzt; eine eigene Datei (Kopie, harter Link) bleibt, wie sie ist.
fn import_memory(main: &Path, dir: &Path, report: &mut LinkReport) {
    if junction::entry(&main.join(MEMORY_FILE)) == Entry::Missing {
        return;
    }
    let link = dir.join(MEMORY_FILE);
    let result = match junction::entry(&link) {
        Entry::Missing => Ok(()),
        Entry::FileLink => fs::remove_file(&link),
        _ => return,
    };
    match result.and_then(|()| fs::write(&link, memory_import(main, &deck_core::paths::home_dir()))) {
        Ok(()) => report.linked.push((MEMORY_FILE.to_string(), LinkKind::Import)),
        Err(e) => report.failed.push((MEMORY_FILE.to_string(), e.to_string())),
    }
}

/// Für jeden Eintrag der Listen, den es im Hauptkonto gibt und im Konto noch nicht, eine
/// Verknüpfung anlegen. Vorhandenes bleibt, wie es ist (auch eine Datei, die inzwischen
/// eine eigene geworden ist). Läuft beim Anlegen, beim Start des Decks und vor jedem
/// Start eines Agenten unter dem Konto: so kommt nach, was erst später entstanden ist.
pub fn link_missing(main: &Path, dir: &Path) -> LinkReport {
    let mut report = LinkReport::default();
    let dirs = LINK_DIRS.iter().map(|n| (*n, true));
    let files = LINK_FILES.iter().map(|n| (*n, false));
    for (name, is_dir) in dirs.chain(files) {
        let (target, link) = (main.join(name), dir.join(name));
        let there = match junction::entry(&target) {
            Entry::Dir | Entry::DirLink => is_dir,
            Entry::File | Entry::FileLink => !is_dir,
            Entry::Missing => false,
        };
        if !there || junction::entry(&link) != Entry::Missing {
            continue;
        }
        match if is_dir { link_dir(&target, &link) } else { link_file(&target, &link) } {
            Ok(kind) => report.linked.push((name.to_string(), kind)),
            Err(why) => report.failed.push((name.to_string(), why)),
        }
    }
    import_memory(main, dir, &mut report);
    report
}

/// `.claude.json` des Hauptkontos einmal übernehmen, ohne dessen Anmeldung
/// (`oauthAccount`): so kennt das neue Konto dieselben vertrauten Ordner und
/// MCP-Server. Fehlt die Quelle oder ist sie kein JSON, legt Claude Code selbst eine an.
fn copy_claude_json(main_json: &Path, dir: &Path) -> io::Result<()> {
    let dst = dir.join(CLAUDE_JSON);
    if junction::entry(&dst) != Entry::Missing {
        return Ok(());
    }
    let Some(Value::Object(mut data)) = deck_core::paths::load_json(main_json) else { return Ok(()) };
    data.remove("oauthAccount");
    deck_core::paths::atomic_write(&dst, &serde_json::to_vec(&Value::Object(data))?)
}

/// Den Ordner eines neuen Kontos anlegen. Gibt es ihn schon als Konto ([`MARKER`]), wird
/// nur nachgepflegt; ein fremder, nicht leerer Ordner wird abgelehnt.
pub fn create_in(main: &Path, main_json: &Path, dir: &Path) -> io::Result<LinkReport> {
    match junction::entry(dir) {
        Entry::Missing => fs::create_dir_all(dir)?,
        Entry::Dir => {
            let foreign = !dir.join(MARKER).is_file() && fs::read_dir(dir)?.next().is_some();
            if foreign {
                return Err(io::Error::new(io::ErrorKind::AlreadyExists, "Ordner gibt es schon und er gehört keinem Konto des Decks"));
            }
        }
        _ => return Err(io::Error::new(io::ErrorKind::AlreadyExists, "am Ort des Konto-Ordners liegt etwas anderes")),
    }
    fs::write(dir.join(MARKER), b"agent-deck\n")?;
    copy_claude_json(main_json, dir)?;
    Ok(link_missing(main, dir))
}

/// Eine Datei des Kontos löschen, auch eine schreibgeschützte.
fn remove_own_file(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(first) => {
            let Ok(meta) = fs::symlink_metadata(path) else { return Err(first) };
            let mut perm = meta.permissions();
            #[allow(clippy::permissions_set_readonly_false)]
            perm.set_readonly(false);
            fs::set_permissions(path, perm)?;
            fs::remove_file(path)
        }
    }
}

/// Einen Ordner leeren und entfernen, ohne je in eine Verknüpfung hineinzugehen: sie
/// selbst wird entfernt, ihr Ziel bleibt unberührt.
fn remove_own_tree(dir: &Path) -> io::Result<()> {
    for e in fs::read_dir(dir)? {
        let path = e?.path();
        match junction::entry(&path) {
            Entry::DirLink => fs::remove_dir(&path)?,
            Entry::FileLink => fs::remove_file(&path)?,
            Entry::File => remove_own_file(&path)?,
            Entry::Dir => remove_own_tree(&path)?,
            Entry::Missing => {}
        }
    }
    fs::remove_dir(dir)
}

/// Den Ordner eines Kontos entfernen. Fehlt er, ist nichts zu tun. Ohne [`MARKER`] wird
/// nichts gelöscht (`InvalidInput`); ist der Pfad selbst eine Verknüpfung, geht nur sie weg.
pub fn remove_in(dir: &Path) -> io::Result<()> {
    match junction::entry(dir) {
        Entry::Missing => Ok(()),
        Entry::DirLink => fs::remove_dir(dir),
        Entry::Dir if dir.join(MARKER).is_file() => remove_own_tree(dir),
        _ => Err(io::Error::new(io::ErrorKind::InvalidInput, "kein Konto-Ordner des Decks, nichts gelöscht")),
    }
}

/// Angemeldet ist ein Konto, wenn seine `.credentials.json` da ist und sich lesen lässt;
/// die E-Mail steht in seiner `.claude.json`.
pub fn sign_in_at(credentials: &Path, claude_json: &Path) -> SignIn {
    let signed_in = deck_core::paths::load_json(credentials).is_some_and(|v| v.as_object().is_some_and(|o| !o.is_empty()));
    let mail = deck_core::paths::load_json(claude_json).as_ref().and_then(crate::usage::account::cli_account_from);
    SignIn { signed_in, mail: mail.filter(|_| signed_in) }
}

/// Die Dateiarbeit an Konto-Ordnern, für die App hinter einem Trait (Tests: Attrappe).
pub trait AccountDirs: Send + Sync {
    /// Den Ordner `dir` als Konto anlegen und mit `main` verknüpfen; `main_json` ist die
    /// `.claude.json` des Hauptkontos.
    fn create(&self, main: &Path, main_json: &Path, dir: &Path) -> io::Result<LinkReport>;
    /// Fehlende Verknüpfungen nachziehen ([`link_missing`]).
    fn repair(&self, main: &Path, dir: &Path) -> LinkReport;
    /// Den Ordner entfernen, ohne Verknüpfungen zu folgen ([`remove_in`]).
    fn remove(&self, dir: &Path) -> io::Result<()>;
    /// Anmeldestand aus den beiden Dateien eines Kontos.
    fn sign_in(&self, credentials: &Path, claude_json: &Path) -> SignIn;
}

/// Die echte Fassung.
#[derive(Debug, Default, Clone, Copy)]
pub struct DiskAccountDirs;

impl AccountDirs for DiskAccountDirs {
    fn create(&self, main: &Path, main_json: &Path, dir: &Path) -> io::Result<LinkReport> {
        guard::check("Konto-Ordner anlegen")?;
        create_in(main, main_json, dir)
    }

    fn repair(&self, main: &Path, dir: &Path) -> LinkReport {
        if guard::check("Konto-Ordner nachpflegen").is_err() || junction::entry(dir) != Entry::Dir {
            return LinkReport::default();
        }
        link_missing(main, dir)
    }

    fn remove(&self, dir: &Path) -> io::Result<()> {
        guard::check("Konto-Ordner entfernen")?;
        remove_in(dir)
    }

    fn sign_in(&self, credentials: &Path, claude_json: &Path) -> SignIn {
        sign_in_at(credentials, claude_json)
    }
}

#[cfg(test)]
#[path = "account_dirs_tests.rs"]
mod tests;
