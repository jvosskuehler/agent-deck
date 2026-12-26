//! Die Konten des Laptops auf dem Server: Ordner anlegen, Anmeldestand, wegräumen
//! (Regeln: `deck_core::remote::accounts`, geteilte Einträge: `deck_core::account_files`).
//!
//! Alles liegt unter `~/.local/share/agent-deck/accounts`: `<Besitzer>` je Konto,
//! `decks/<Kennung>.json` mit der letzten Liste jedes Laptops. Ein Ordner geht erst weg,
//! wenn kein Laptop das Konto mehr führt und keine Sitzung darin läuft.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use deck_core::account_files::{CLAUDE_JSON, CREDENTIALS, LINK_DIRS, LINK_FILES, MARKER, MEMORY_FILE, memory_import, without_sign_in};
use deck_core::claude::session_copy::{Owner, owner_of_config};
use deck_core::paths::{atomic_write, load_json, save_json};
use deck_core::remote::accounts::{AccountLogin, LoginState, Place, ServerAccount, place};
use deck_core::remote::launch::ServerSpec;
use deck_core::remote::probe::{Login, parse_login};
use serde_json::{Map, Value};

use super::session::load_spec;
use super::{Dirs, workers};

const NAME: &str = "accounts";
const DECKS: &str = "decks";
const LOGIN_MARK: &str = "agentdeck:login";
/// Diese Ordner braucht es schon vor dem ersten Start: sonst legt Claude sie im Ordner des
/// Kontos an, und ein Gespräch wäre nach dem Wechsel nicht zu finden.
const NEEDED: [&str; 5] = ["projects", "file-history", "session-env", "sessions", "todos"];

pub fn root(dirs: &Dirs) -> PathBuf {
    dirs.base().join(NAME)
}

/// Claudes Ordner des Kontos; `None` = `~/.claude`, dann bleibt `CLAUDE_CONFIG_DIR` weg.
pub fn config_dir(dirs: &Dirs, p: &Place) -> Option<PathBuf> {
    match p {
        Place::Home => None,
        Place::Own(key) => Some(root(dirs).join(key)),
    }
}

pub fn claude_json(dirs: &Dirs, p: &Place) -> PathBuf {
    config_dir(dirs, p).unwrap_or_else(|| dirs.home.clone()).join(CLAUDE_JSON)
}

pub fn owner_at(dirs: &Dirs, p: &Place) -> Option<Owner> {
    load_json(&claude_json(dirs, p)).as_ref().and_then(owner_of_config)
}

pub fn place_of(dirs: &Dirs, a: &ServerAccount) -> Option<Place> {
    let signed_in = a.key().is_some_and(|k| root(dirs).join(k).join(CREDENTIALS).is_file());
    place(a, owner_at(dirs, &Place::Home).as_ref(), signed_in)
}

fn deck_file(dirs: &Dirs, deck: &str) -> PathBuf {
    root(dirs).join(DECKS).join(format!("{deck}.json"))
}

/// Die letzte Liste dieses Laptops.
pub fn noted(dirs: &Dirs, deck: &str) -> Vec<ServerAccount> {
    noted_in(&deck_file(dirs, deck))
}

fn noted_in(path: &Path) -> Vec<ServerAccount> {
    load_json(path).and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default()
}

/// Wer sich auf dem Laptop abgemeldet hat, bleibt hier derselbe: sonst verlöre der Server
/// die Anmeldung, nur weil der Laptop gerade keine hat. Die E-Mail fehlt in Startangaben.
fn completed(mut a: ServerAccount, before: &[ServerAccount]) -> ServerAccount {
    if let Some(b) = before.iter().find(|b| b.id == a.id) {
        a.owner = a.owner.or_else(|| b.owner.clone());
        if a.owner == b.owner {
            a.mail = a.mail.or_else(|| b.mail.clone());
        }
    }
    a
}

/// Das Konto aus einer Startangabe, ergänzt um das, was der Server schon weiß.
pub fn known(dirs: &Dirs, deck: &str, a: &ServerAccount) -> ServerAccount {
    completed(a.clone(), &noted(dirs, deck))
}

/// Die Liste eines Laptops übernehmen: Ordner anlegen, Überzähliges entfernen. Dazu, was
/// dabei schiefging.
pub fn apply(dirs: &Dirs, deck: &str, list: Vec<ServerAccount>) -> (Vec<ServerAccount>, Vec<String>) {
    let file = deck_file(dirs, deck);
    let before = noted_in(&file);
    let list: Vec<ServerAccount> = list.into_iter().map(|a| completed(a, &before)).collect();
    if list != before
        && let Err(e) = serde_json::to_value(&list).map_err(io::Error::from).and_then(|v| save_json(&file, &v))
    {
        return (list, vec![format!("REMOTE_ACCOUNTS_NOTE_FAILED: {e}")]);
    }
    let mut failed = Vec::new();
    for a in list.iter().filter(|a| place_of(dirs, a).is_some()) {
        if let Err(e) = ensure(dirs, a) {
            failed.push(format!("REMOTE_ACCOUNT_DIR_FAILED {}: {e}", a.id));
        }
    }
    drop_unused(dirs, &mut failed);
    (list, failed)
}

/// Den Ordner des Kontos anlegen oder nachpflegen. Rückgabe wie [`config_dir`].
pub fn ensure(dirs: &Dirs, a: &ServerAccount) -> io::Result<Option<PathBuf>> {
    let Some(p) = place_of(dirs, a) else { return Err(io::Error::new(io::ErrorKind::InvalidInput, "Konto ohne Besitzer")) };
    let Some(dir) = config_dir(dirs, &p) else { return Ok(None) };
    fs::create_dir_all(&dir)?;
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
    fs::write(dir.join(MARKER), b"agent-deck\n")?;
    let main = dirs.home.join(".claude");
    for name in NEEDED {
        fs::create_dir_all(main.join(name))?;
    }
    link_missing(&main, &dir)?;
    let memory = dir.join(MEMORY_FILE);
    if main.join(MEMORY_FILE).exists() && !there(&memory) {
        atomic_write(&memory, memory_import(&main, &dirs.home).as_bytes())?;
    }
    let config = dir.join(CLAUDE_JSON);
    if !there(&config)
        && let Some(Value::Object(data)) = load_json(&dirs.home.join(CLAUDE_JSON))
    {
        save_json(&config, &Value::Object(without_sign_in(data)))?;
        fs::set_permissions(&config, fs::Permissions::from_mode(0o600))?;
    }
    Ok(Some(dir))
}

fn there(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok()
}

fn link_missing(main: &Path, dir: &Path) -> io::Result<()> {
    for name in LINK_DIRS.iter().chain(&LINK_FILES) {
        let (target, link) = (main.join(name), dir.join(name));
        let kind_fits = if LINK_DIRS.contains(name) { target.is_dir() } else { target.is_file() };
        if !kind_fits || there(&link) {
            continue;
        }
        match symlink(&target, &link) {
            // Fenster und Verbindung pflegen denselben Ordner manchmal zugleich.
            Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
            _ => {}
        }
    }
    Ok(())
}

/// Vertraute Ordner und die erledigte Einrichtung gelten für jedes Konto dieses Nutzers:
/// sonst stünde nach einem Wechsel mitten in der Arbeit eine Rückfrage im Weg.
pub fn carry_over(dirs: &Dirs, dir: &Path, cwd: &str) {
    let path = dir.join(CLAUDE_JSON);
    let mut own = match load_json(&path) {
        Some(Value::Object(m)) => m,
        None if !there(&path) => Map::new(),
        _ => return,
    };
    let others: Vec<Value> = [dirs.home.join(CLAUDE_JSON)].into_iter().chain(folders(dirs).into_iter().filter(|d| d != dir).map(|d| d.join(CLAUDE_JSON))).filter_map(|p| load_json(&p)).collect();
    let yes = |v: Option<&Value>| v.and_then(Value::as_bool) == Some(true);
    let mut changed = false;
    if !yes(own.get("hasCompletedOnboarding")) && others.iter().any(|o| yes(o.get("hasCompletedOnboarding"))) {
        own.insert("hasCompletedOnboarding".into(), true.into());
        changed = true;
    }
    let trusted = |v: &Value| yes(v.get("projects").and_then(|p| p.get(cwd)).and_then(|p| p.get("hasTrustDialogAccepted")));
    if !trusted(&Value::Object(own.clone())) && others.iter().any(trusted) {
        let projects = own.entry("projects").or_insert_with(|| Value::Object(Map::new()));
        if let Some(p) = projects.as_object_mut() {
            let entry = p.entry(cwd).or_insert_with(|| Value::Object(Map::new()));
            if let Some(e) = entry.as_object_mut() {
                e.insert("hasTrustDialogAccepted".into(), true.into());
                changed = true;
            }
        }
    }
    if changed {
        let _ = save_json(&path, &Value::Object(own));
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
    }
}

/// Die Konto-Ordner, die das Deck angelegt hat.
fn folders(dirs: &Dirs) -> Vec<PathBuf> {
    let all = fs::read_dir(root(dirs)).into_iter().flatten().flatten();
    all.filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.path()).filter(|p| p.join(MARKER).is_file()).collect()
}

fn drop_unused(dirs: &Dirs, failed: &mut Vec<String>) {
    let mut used: BTreeSet<String> = BTreeSet::new();
    let Ok(decks) = fs::read_dir(root(dirs).join(DECKS)) else { return };
    for e in decks.flatten() {
        let Some(list) = load_json(&e.path()).and_then(|v| serde_json::from_value::<Vec<ServerAccount>>(v).ok()) else {
            // Unlesbar: welche Konten dieser Laptop führt, ist unbekannt. Dann bleibt alles.
            return;
        };
        used.extend(list.iter().filter_map(ServerAccount::key));
    }
    used.extend(dirs.names("").iter().filter_map(|n| load_spec(dirs, n)?.account?.key()));
    used.extend(workers::used_accounts(dirs));
    for dir in folders(dirs) {
        if dir.file_name().is_some_and(|n| !used.contains(&*n.to_string_lossy()))
            && let Err(e) = remove_own_tree(&dir)
        {
            failed.push(format!("REMOTE_ACCOUNT_REMOVE_FAILED: {e}"));
        }
    }
}

/// Entfernt den Ordner, ohne je einer Verknüpfung zu folgen: dahinter liegt `~/.claude`.
fn remove_own_tree(dir: &Path) -> io::Result<()> {
    for e in fs::read_dir(dir)? {
        let e = e?;
        if e.file_type()?.is_dir() { remove_own_tree(&e.path())? } else { fs::remove_file(e.path())? }
    }
    fs::remove_dir(dir)
}

/// Welches Konto des Laptops eine Sitzung benutzt. Sitzungen aus einer älteren Fassung
/// laufen unter `~/.claude`; ist dort jemand angemeldet, den der Laptop nicht führt: keins.
pub fn account_of(dirs: &Dirs, list: &[ServerAccount], spec: &ServerSpec) -> Option<String> {
    let by_owner = |o: &Owner| list.iter().find(|a| a.owner.as_ref() == Some(o)).map(|a| a.id.clone());
    if let [only] = list
        && only.only
        && spec.account.as_ref().is_none_or(|a| a.is_main() || a.owner.is_none() || a.owner == only.owner)
    {
        return Some(only.id.clone());
    }
    match &spec.account {
        Some(a) => a.owner.as_ref().map_or_else(|| list.iter().find(|l| l.id == a.id).map(|l| l.id.clone()), by_owner),
        None => match owner_at(dirs, &Place::Home) {
            Some(o) if list.iter().any(|a| a.owner.is_some()) => by_owner(&o),
            _ => list.iter().find(|a| a.is_main()).map(|a| a.id.clone()),
        },
    }
}

/// Fragt Claude je Ordner nach der Anmeldung; „home“ = ohne `CLAUDE_CONFIG_DIR`. In einer
/// Login-Shell, weil `claude` oft nur dort im PATH steht.
const STATUS: &str = concat!(deck_core::find_claude!(), r#"for d in "$@"; do printf '\nagentdeck:login\n'; if [ "$d" = home ]; then claude auth status --json || claude auth status; else CLAUDE_CONFIG_DIR="$d" claude auth status --json; fi; done"#);

fn statuses(places: &[&Place], dirs: &Dirs, now: f64) -> Vec<Login> {
    let args = places.iter().map(|p| config_dir(dirs, p).map_or_else(|| "home".into(), |d| d.to_string_lossy().into_owned()));
    let out = Command::new("bash").args(["-lic", STATUS, "deck"]).args(args).stdin(Stdio::null()).stderr(Stdio::null()).output();
    let text = out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    let mut all: Vec<Login> = text.split(&format!("\n{LOGIN_MARK}\n")).skip(1).map(|t| parse_login(t, now)).collect();
    all.resize(places.len(), Login::default());
    all
}

/// Der Anmeldestand jedes Kontos. Startet `claude` je Konto einmal, dauert also.
pub fn logins(dirs: &Dirs, list: &[ServerAccount], now: f64) -> Vec<AccountLogin> {
    let places: Vec<Option<Place>> = list.iter().map(|a| place_of(dirs, a)).collect();
    states(dirs, list, &places, now)
}

/// Wie [`logins`], aber an festen Orten: eine Anmeldung selbst kann den Ort ändern.
pub fn states(dirs: &Dirs, list: &[ServerAccount], places: &[Option<Place>], now: f64) -> Vec<AccountLogin> {
    // Ohne Anmeldedatei ist ein eigener Ordner sicher nicht angemeldet, auch wenn auf dem
    // Server ein Schlüssel in der Umgebung steht.
    let asks = |p: &Place| config_dir(dirs, p).is_none_or(|d| d.join(CREDENTIALS).is_file());
    let ask: Vec<&Place> = places.iter().flatten().filter(|p| asks(p)).collect();
    let mut found = if ask.is_empty() { Vec::new() } else { statuses(&ask, dirs, now) }.into_iter();
    list.iter()
        .zip(places)
        .map(|(a, p)| {
            let login = p.as_ref().filter(|p| asks(p)).and_then(|_| found.next()).unwrap_or_default();
            let owner = p.as_ref().and_then(|p| owner_at(dirs, p));
            AccountLogin { id: a.id.clone(), state: LoginState::of(a, owner.as_ref(), &login, now), until: login.until }
        })
        .collect()
}

/// Ändert sich, sobald sich an einem der Orte jemand an- oder abmeldet.
pub fn login_stamp(dirs: &Dirs) -> String {
    let home = dirs.home.join(".claude");
    let mut dirs_: Vec<PathBuf> = folders(dirs);
    dirs_.sort();
    dirs_.push(home);
    let of = |p: PathBuf| fs::metadata(p.join(CREDENTIALS)).ok().and_then(|m| m.modified().ok());
    dirs_.into_iter().map(|p| format!("{:?};", of(p))).collect()
}
