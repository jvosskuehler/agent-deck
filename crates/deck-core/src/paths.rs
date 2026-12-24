//! Ein Ort für alle Pfade: App-Datenordner, State-Ordner, atomares JSON.
//!
//! Die Python-Fassung legte ihre Laufzeit-JSONs (Bindungen, Reihenfolge, Tickets …)
//! neben den Code. Diese Fassung legt sie nach `%LOCALAPPDATA%\claude-agent-deck\`,
//! denn eine installierte App hat kein beschreibbares Repo neben sich. Die
//! Zustandsdateien der Hooks liegen in `…\claude-agent-deck\state\`.
//!
//! Jede Funktion, die eine Datei anfasst, bekommt ihren Ordner als Parameter. Die
//! Vorgaben (`state_dir()`, `app_dir()`) ruft nur der Aufrufer ganz oben; Tests reichen
//! einen Wegwerf-Ordner herein und erreichen so nie die echten Dateien des Nutzers.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use serde_json::Value;
/// Name des Ordners unter `%LOCALAPPDATA%`, gemeinsam mit der Python-Fassung.
pub const APP_DIR_NAME: &str = "claude-agent-deck";

// Laufzeitdateien der App (in `app_dir()`), Namen wie in der Python-Fassung.
pub const BINDINGS_FILE: &str = "bindings.json";
pub const EFFORT_FILE: &str = "slot_effort.json";
pub const SETTINGS_FILE: &str = "deck_settings.json";
pub const TICKETS_FILE: &str = "tickets.json";
pub const ORDER_FILE: &str = "slot_order.json";
pub const WIN_ORDER_FILE: &str = "win_order.json";
pub const WT_HOSTS_FILE: &str = "wt_hosts.json";
/// Die Infozeile (Claude Codes `statusLine`), die vor dem Deck da war:
/// `{"statusLine": <alter Wert>}`. `deck-setup install` legt sie an, `deck-statusline`
/// ruft ihr Kommando weiter auf, `deck-setup uninstall` legt sie zurück.
pub const STATUSLINE_BACKUP_FILE: &str = "statusline.before.json";
/// Dasselbe für die Claude-Einstellungen in der WSL-Distro der Agenten (`deck-setup install
/// --wsl`); `deck-statusline` ruft sie dann in der Distro auf (`wsl.exe -e sh -c`).
pub const STATUSLINE_BACKUP_WSL_FILE: &str = "statusline.before.wsl.json";

fn env_nonempty(key: &str) -> Option<String> {
    std::env::var(key).ok().filter(|v| !v.is_empty())
}

/// Heimatordner wie Pythons `os.path.expanduser("~")`: unter Windows `USERPROFILE`,
/// sonst `HOMEDRIVE` + `HOMEPATH`; anderswo `HOME`.
pub fn home_dir() -> PathBuf {
    if cfg!(windows) {
        if let Some(p) = env_nonempty("USERPROFILE") {
            return PathBuf::from(p);
        }
        if let (Some(d), Some(p)) = (env_nonempty("HOMEDRIVE"), env_nonempty("HOMEPATH")) {
            return PathBuf::from(format!("{d}{p}"));
        }
    }
    PathBuf::from(env_nonempty("HOME").unwrap_or_else(|| ".".into()))
}

/// Claude Codes Konfigurationsordner: `CLAUDE_CONFIG_DIR`, sonst `~/.claude`. Darin
/// liegen `settings.json`, `projects\` (Transcripts) und `.credentials.json`. Wer den
/// Ordner verlegt hat, soll nicht durchs Raster fallen; alle Stellen fragen hier.
///
/// Der Ordner eines weiteren Kontos zählt nicht: wer aus dem Fenster eines Agenten startet
/// (Installer, `deck-setup`), erbt dessen `CLAUDE_CONFIG_DIR` und schriebe sonst in die
/// Verknüpfungen dieses Kontos statt in die Einrichtung des Rechners.
pub fn claude_dir() -> PathBuf {
    let set = std::env::var_os("CLAUDE_CONFIG_DIR").filter(|d| !crate::accounts::is_account_dir(Path::new(d), &app_dir()));
    claude_dir_in(set.as_deref(), &home_dir())
}

/// [`claude_dir`] mit hereingereichter Umgebung (Tests). Leer = nicht gesetzt.
pub fn claude_dir_in(config_dir: Option<&std::ffi::OsStr>, home: &Path) -> PathBuf {
    config_dir.filter(|v| !v.is_empty()).map_or_else(|| home.join(".claude"), PathBuf::from)
}

/// `%LOCALAPPDATA%`, ersatzweise der Heimatordner (wie `paths.STATE_DIR` in Python).
pub fn local_app_data() -> PathBuf {
    env_nonempty("LOCALAPPDATA").map_or_else(home_dir, PathBuf::from)
}

/// `%LOCALAPPDATA%\claude-agent-deck`: Laufzeitdateien der App.
pub fn app_dir() -> PathBuf {
    local_app_data().join(APP_DIR_NAME)
}

/// `%LOCALAPPDATA%\claude-agent-deck\state`: hier schreiben die Hooks.
pub fn state_dir() -> PathBuf {
    app_dir().join("state")
}

/// `state\<slot>.json`: Zustand eines Slots (report-Hook).
pub fn state_path(dir: &Path, slot: &str) -> PathBuf {
    dir.join(format!("{slot}.json"))
}

/// `state\<slot>.live.json`: Live-Werte der statusLine.
pub fn live_path(dir: &Path, slot: &str) -> PathBuf {
    dir.join(format!("{slot}.live.json"))
}

/// `state\<slot>.ticket`: vom Agenten selbst gefundene Ticket-ID (Klartext, eine Zeile),
/// geschrieben bei der Zuweisung „Im Chat suchen“, bei der das Deck die ID vorher nicht
/// kennt.
pub fn found_ticket_path(dir: &Path, slot: &str) -> PathBuf {
    dir.join(format!("{slot}.ticket"))
}

/// `state\<slot>.worktree`: absoluter Pfad des git worktree, den der Agent für sein
/// Ticket angelegt hat. Beim Schließen des Agenten räumt das Deck genau diesen auf.
pub fn worktree_marker_path(dir: &Path, slot: &str) -> PathBuf {
    dir.join(format!("{slot}.worktree"))
}

/// `state\<slot>.progress`: angesagte Schritte des Agenten (`deck-report progress`, JSON,
/// Format in `standby_progress`). Bewusst nicht `.json`: `slot_state::read_all` hielte die
/// Datei sonst für den Zustand eines Slots.
pub fn progress_path(dir: &Path, slot: &str) -> PathBuf {
    dir.join(format!("{slot}.progress"))
}

/// Liegt diese (leere) Datei im App-Ordner, gibt `deck-report` dem Agenten beim
/// SessionStart die Regel zum Fortschritt mit. Die App legt sie an, solange die
/// Standby-Ablage das wünscht.
pub const STANDBY_RULE_FILE: &str = "standby_rule.on";

/// JSON lesen; fehlt, ist halb geschrieben oder kaputt: `None` (nie ein Fehler).
pub fn load_json(path: &Path) -> Option<Value> {
    let bytes = fs::read(path).ok()?;
    let text = std::str::from_utf8(&bytes).ok()?;
    serde_json::from_str(strip_bom(text)).ok()
}

/// Text ohne UTF-8-BOM. Windows PowerShell 5.1 (`Set-Content -Encoding UTF8`) und manche
/// Editoren schreiben eins vor JSON; Claude Code liest solche Dateien, serde_json nicht
/// (gemessen 17.11.2026 auf der Test-VM: deck-setup verweigerte die settings.json).
pub fn strip_bom(text: &str) -> &str {
    text.strip_prefix('\u{FEFF}').unwrap_or(text)
}

static WRITES: AtomicU32 = AtomicU32::new(0);

/// Atomar schreiben: erst eine Zwischendatei daneben, dann ersetzen, nie halbe Dateien.
/// Legt den Zielordner bei Bedarf an. Die Zwischendatei heißt je Prozess und Aufruf anders:
/// zwei Hooks desselben Agenten schreiben sonst in dieselbe und verlieren eine Meldung.
pub fn atomic_write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let n = WRITES.fetch_add(1, Ordering::Relaxed);
    atomic_write_with(path, bytes, &format!(".{}-{n}.tmp", std::process::id()))
}

/// Ersetzen, auch wenn ein anderer die Zieldatei in diesem Moment liest oder selbst ersetzt:
/// Windows meldet dann kurz „kein Zugriff“.
fn replace(tmp: &Path, path: &Path) -> io::Result<()> {
    for wait_ms in [1, 2, 4, 8, 16] {
        match fs::rename(tmp, path) {
            Err(e) if matches!(e.raw_os_error(), Some(5 | 32)) => std::thread::sleep(Duration::from_millis(wait_ms)),
            done => return done,
        }
    }
    fs::rename(tmp, path)
}

/// Wie [`atomic_write`], aber über die Zwischendatei `<path><suffix>`. Ein eigenes
/// Anhängsel braucht, wer dieselbe Datei aus mehreren Prozessen schreibt (gemeinsamer
/// Usage-Cache) oder fremde Dateien anfasst, deren `.tmp` einem anderen gehören könnte.
/// Scheitert das Schreiben, bleibt keine Zwischendatei liegen.
pub fn atomic_write_with(path: &Path, bytes: &[u8], suffix: &str) -> io::Result<()> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }
    // Durch eine Verknüpfung hindurch schreiben: Ersetzen träfe sonst den Link selbst, und
    // die Datei eines weiteren Kontos wäre danach eine eigene, die niemand mehr nachzieht.
    let linked = fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink()).then(|| fs::canonicalize(path).ok()).flatten();
    let path = linked.as_deref().unwrap_or(path);
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(suffix);
    let tmp = PathBuf::from(tmp);
    let written = fs::File::create(&tmp).and_then(|mut f| f.write_all(bytes)).and_then(|()| replace(&tmp, path));
    if written.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    written
}

/// JSON atomar schreiben, kompakt und als UTF-8.
pub fn save_json(path: &Path, data: &Value) -> io::Result<()> {
    atomic_write(path, &serde_json::to_vec(data)?)
}
