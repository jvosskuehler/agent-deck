//! Mehrere Claude-Konten: welche es gibt, welches der Standard ist und was im Zweifel gilt.
//!
//! Claude Code hält je Konfigurationsordner (`CLAUDE_CONFIG_DIR`) genau eine Anmeldung.
//! Ein weiteres Konto ist darum ein zweiter Ordner, dessen Einträge auf den ersten zeigen
//! (`deck_services::account_dirs`): alles geteilt außer der Anmeldung. Hier steht nur das
//! Modell in `deck_settings.json`:
//!
//! * `accounts`: Liste `{id, label, dir}`. Das Hauptkonto steht nicht darin: Id
//!   [`MAIN`], Ordner = Claudes eigener, nicht entfernbar. Ein Eintrag mit der Id `main`
//!   trägt nur seinen Namen.
//! * `default_account`: unter welchem Konto neue Agenten starten und wohin alle ziehen,
//!   die nicht festgelegt sind. Fehlt oder unbekannt = Hauptkonto.
//!
//! Ein Konto, das es nicht mehr gibt, zählt überall als Hauptkonto: so bleibt nach einem
//! von Hand gelöschten Eintrag kein Agent ohne Konto zurück.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::i18n::Lang;
use crate::text::char_len;

/// Id des Hauptkontos.
pub const MAIN: &str = "main";
pub const ACCOUNTS: &str = "accounts";
pub const DEFAULT: &str = "default_account";
/// Längster Kontoname: er steht in der kleinen Pille an der Kachel.
pub const LABEL_MAX: usize = 8;
/// Ordner der weiteren Konten unter dem App-Ordner.
pub const DIR_NAME: &str = "accounts";
/// Ordner der Arbeiter daneben: je Arbeiter eine Verknüpfung auf den Ordner seines Kontos.
pub const WORKER_SLOTS: &str = "slots";
/// Umgebungsvariable mit dem Kontonamen im Fenster des Agenten (für die Statuszeile).
pub const ENV_LABEL: &str = "AGENT_DECK_ACCOUNT";
/// Umgebungsvariable mit der Konto-Id im Fenster des Agenten; ohne sie gilt [`MAIN`].
pub const ENV_ID: &str = "AGENT_DECK_ACCOUNT_ID";
/// Datei je Slot: unter welchem Konto sein claude läuft ([`SlotAccount`]).
pub const SLOT_FILE: &str = "slot_account.json";

/// Ein Konto, fertig aufgelöst.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    pub id: String,
    pub label: String,
    /// Claudes Konfigurationsordner dieses Kontos.
    pub dir: PathBuf,
}

/// Was `slot_account.json` je Slot hält. Kein Eintrag = Hauptkonto, nicht festgelegt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlotAccount {
    /// Unter diesem Konto wurde der claude-Prozess des Agenten gestartet.
    pub account: String,
    /// Festgelegt: folgt dem Standard nicht.
    #[serde(default)]
    pub pinned: bool,
    /// Auf dieses Konto festgelegt, solange der Umzug dorthin noch aussteht; danach
    /// steht es in `account`, und das Feld fällt weg.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pin_to: Option<String>,
}

impl SlotAccount {
    /// Das Konto, auf das der Agent festgelegt ist (`None` = folgt dem Standard).
    pub fn pin(&self) -> Option<&str> {
        self.pinned.then(|| self.pin_to.as_deref().unwrap_or(&self.account))
    }
}

/// Eine Id geht in Pfade und in den Namen eines Mutex: nur Kleinbuchstaben und Ziffern.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 16 && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

/// „Konto 2“ für das zweite Konto der Liste (`index` zählt ab 0).
pub fn default_label(index: usize, lang: Lang) -> String {
    format!("{} {}", lang.l("Konto", "Account"), index + 1)
}

/// Einen Kontonamen prüfen: getrimmt, nicht leer, höchstens [`LABEL_MAX`] Zeichen, keine
/// Steuerzeichen (er landet in der Statuszeile eines Terminals).
pub fn clean_label(raw: &str, lang: Lang) -> Result<String, String> {
    let label = raw.trim();
    if label.is_empty() {
        return Err(lang.l("Der Name darf nicht leer sein.", "The name must not be empty.").into());
    }
    if char_len(label) > LABEL_MAX || label.chars().any(char::is_control) {
        return Err(lang.l("Der Name darf höchstens 8 Zeichen haben.", "The name can have at most 8 characters.").into());
    }
    Ok(label.to_string())
}

/// Der Satz, mit dem das Entfernen eines Kontos abgelehnt wird, unter dem noch `used`
/// offene Agenten laufen.
pub fn in_use_text(label: &str, used: usize, lang: Lang) -> String {
    match (lang.is_english(), used) {
        (true, 1) => format!("1 open agent still runs under {label}."),
        (true, _) => format!("{used} open agents still run under {label}."),
        (false, 1) => format!("Unter {label} läuft noch 1 offener Agent."),
        (false, _) => format!("Unter {label} laufen noch {used} offene Agenten."),
    }
}

fn entries(settings: &Map<String, Value>) -> impl Iterator<Item = &Map<String, Value>> {
    settings.get(ACCOUNTS).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_object)
}

fn entry_text<'a>(e: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    e.get(key).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty())
}

fn entry_label(e: &Map<String, Value>) -> Option<String> {
    entry_text(e, "label").and_then(|l| clean_label(l, Lang::German).ok())
}

/// Alle Konten: das Hauptkonto zuerst (Ordner `main_dir`), dann die Liste in ihrer
/// Reihenfolge. Einträge ohne brauchbare Id oder ohne Ordner und doppelte fallen weg. Die
/// Stelle in dieser Liste ist der `index` der Ansicht (Farbe des Kontos).
pub fn list(settings: &Map<String, Value>, main_dir: &Path, lang: Lang) -> Vec<Account> {
    let main_label = entries(settings).find(|e| entry_text(e, "id") == Some(MAIN)).and_then(entry_label);
    let mut out = vec![Account { id: MAIN.into(), label: main_label.unwrap_or_else(|| default_label(0, lang)), dir: main_dir.to_path_buf() }];
    for e in entries(settings) {
        let (Some(id), Some(dir)) = (entry_text(e, "id"), entry_text(e, "dir")) else { continue };
        if !valid_id(id) || out.iter().any(|a| a.id == id) {
            continue;
        }
        let label = entry_label(e).unwrap_or_else(|| default_label(out.len(), lang));
        out.push(Account { id: id.to_string(), label, dir: PathBuf::from(dir) });
    }
    out
}

/// Gibt es mehr als ein Konto? Sonst bleibt die Oberfläche, wie sie immer war.
pub fn several(accounts: &[Account]) -> bool {
    accounts.len() > 1
}

/// Eine Id auf ein Konto abbilden, das es gibt: unbekannt = Hauptkonto.
pub fn resolve<'a>(accounts: &'a [Account], id: &str) -> &'a Account {
    accounts.iter().find(|a| a.id == id).or_else(|| accounts.first()).expect("das Hauptkonto steht immer in der Liste")
}

/// Stelle eines Kontos in der Liste (unbekannt = 0, das Hauptkonto).
pub fn index_of(accounts: &[Account], id: &str) -> usize {
    accounts.iter().position(|a| a.id == id).unwrap_or(0)
}

/// Das Standardkonto: `default_account`, fehlt oder unbekannt = Hauptkonto.
pub fn default_id(settings: &Map<String, Value>, accounts: &[Account]) -> String {
    let wanted = settings.get(DEFAULT).and_then(Value::as_str).unwrap_or(MAIN);
    resolve(accounts, wanted).id.clone()
}

/// Die nächste freie Id (`a2`, `a3` …).
pub fn next_id(settings: &Map<String, Value>) -> String {
    let taken: Vec<&str> = entries(settings).filter_map(|e| entry_text(e, "id")).collect();
    (2..).map(|n| format!("a{n}")).find(|id| !taken.contains(&id.as_str())).expect("endlos viele Ids")
}

/// Ordner eines neuen Kontos unter dem App-Ordner.
pub fn dir_for(app_dir: &Path, id: &str) -> PathBuf {
    app_dir.join(DIR_NAME).join(id)
}

/// Liegt `dir` im Ordner der weiteren Konten oder in dem der Arbeiter? Daran erkennt das
/// Deck beim Start einen geerbten `CLAUDE_CONFIG_DIR` (ein Agent oder ein Arbeiter hat es
/// gestartet): der ist nicht der Ordner des Hauptkontos.
pub fn is_account_dir(dir: &Path, app_dir: &Path) -> bool {
    let norm = |p: &Path| p.to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_lowercase();
    let dir = norm(dir);
    [DIR_NAME, WORKER_SLOTS].iter().any(|name| dir.starts_with(&format!("{}\\", norm(&app_dir.join(name)))))
}

fn list_mut(settings: &mut Map<String, Value>) -> &mut Vec<Value> {
    let slot = settings.entry(ACCOUNTS).or_insert_with(|| Value::Array(Vec::new()));
    if !slot.is_array() {
        *slot = Value::Array(Vec::new());
    }
    slot.as_array_mut().expect("eben sichergestellt")
}

fn has_id(v: &Value, id: &str) -> bool {
    v.get("id").and_then(Value::as_str).map(str::trim) == Some(id)
}

/// Ein neues Konto eintragen.
pub fn add(settings: &mut Map<String, Value>, id: &str, label: &str, dir: &Path) {
    list_mut(settings).push(json!({"id": id, "label": label, "dir": dir.to_string_lossy()}));
}

/// Den Namen eines Kontos setzen. Das Hauptkonto bekommt dafür einen Eintrag nur mit Namen.
pub fn rename(settings: &mut Map<String, Value>, id: &str, label: &str) {
    let list = list_mut(settings);
    match list.iter_mut().find(|v| has_id(v, id)).and_then(Value::as_object_mut) {
        Some(e) => {
            e.insert("label".into(), label.into());
        }
        None if id == MAIN => list.insert(0, json!({"id": MAIN, "label": label})),
        None => {}
    }
}

/// Ein Konto aus der Liste nehmen (das Hauptkonto bleibt). `true` = es stand darin.
pub fn remove(settings: &mut Map<String, Value>, id: &str) -> bool {
    if id == MAIN {
        return false;
    }
    let list = list_mut(settings);
    let before = list.len();
    list.retain(|v| !has_id(v, id));
    list.len() != before
}

/// Den Standard setzen; das Hauptkonto steht als fehlender Schlüssel in der Datei.
pub fn set_default(settings: &mut Map<String, Value>, id: &str) {
    if id == MAIN {
        settings.remove(DEFAULT);
    } else {
        settings.insert(DEFAULT.into(), id.into());
    }
}
