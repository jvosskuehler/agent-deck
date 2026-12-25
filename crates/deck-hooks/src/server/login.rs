//! `deck-server login <spec>`: führt im Fenster des Laptops nacheinander durch alle
//! fehlenden Anmeldungen. `claude` öffnet auf dem Server keinen Browser; die Adresse der
//! Anmeldeseite geht über [`pages`] an den Laptop, der sie dort öffnet.

use std::fs;
use std::io::{BufRead, Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use deck_core::account_files::{CREDENTIALS, SIGNED_IN_AS};
use deck_core::paths::{load_json, save_json};
use deck_core::remote::accounts::{ENV_PAGES, LoginSpec, LoginState, PAGE_MARK, Place, ServerAccount};
use deck_core::remote::slots::valid_name;
use serde_json::Value;

use super::{Dirs, accounts};
use crate::env::unix_now;

const TRIES: u32 = 3;
const LOGIN: &str = concat!(deck_core::find_claude!(), r#"if [ -n "$1" ]; then export CLAUDE_CONFIG_DIR="$1"; fi
if [ -n "$3" ]; then export BROWSER="$3"; fi
if [ -n "$2" ] && claude auth login --help 2>/dev/null </dev/null | grep -q -- --email; then exec claude auth login --email "$2"; fi
exec claude auth login"#);
const LOGOUT: &str = concat!(deck_core::find_claude!(), r#"if [ -n "$1" ]; then export CLAUDE_CONFIG_DIR="$1"; fi
exec claude auth logout"#);
const FOUND: &str = concat!(deck_core::find_claude!(), "command -v claude >/dev/null");

fn pages_dir(dirs: &Dirs, run: &str) -> Option<PathBuf> {
    valid_name(run).then(|| dirs.base().join("login").join(run))
}

/// `claude` in einer Login-Shell; `args` kommen dort als `$1` … an, nie als Programmtext.
fn shell(script: &str, args: &[&str]) -> Command {
    let mut c = Command::new("bash");
    c.args(["-lic", script, "deck"]).args(args);
    c
}

fn sign_out(dirs: &Dirs, p: &Place) {
    let dir = accounts::config_dir(dirs, p);
    let text = dir.as_ref().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
    let _ = shell(LOGOUT, &[&text]).status();
    if let Some(d) = dir {
        let _ = fs::remove_file(d.join(CREDENTIALS));
    }
}

/// Eine Anmeldung, die noch gilt, nur im Speicher: meldet sich beim Erneuern jemand anders
/// an, kommt sie zurück.
struct Kept {
    credentials: PathBuf,
    secret: Vec<u8>,
    config: PathBuf,
    owner: Option<Value>,
}

impl Kept {
    fn of(dirs: &Dirs, p: &Place) -> Option<Kept> {
        let credentials = accounts::config_dir(dirs, p).unwrap_or_else(|| dirs.home.join(".claude")).join(CREDENTIALS);
        let config = accounts::claude_json(dirs, p);
        let owner = load_json(&config).and_then(|v| v.get(SIGNED_IN_AS).cloned());
        Some(Kept { secret: fs::read(&credentials).ok()?, credentials, config, owner })
    }

    fn put_back(&self) -> std::io::Result<()> {
        let new = self.credentials.with_extension("new");
        let _ = fs::remove_file(&new);
        let mut f = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&new)?;
        f.write_all(&self.secret)?;
        fs::rename(&new, &self.credentials)?;
        if let (Some(Value::Object(mut data)), Some(owner)) = (load_json(&self.config), &self.owner) {
            data.insert(SIGNED_IN_AS.into(), owner.clone());
            save_json(&self.config, &Value::Object(data))?;
            fs::set_permissions(&self.config, fs::Permissions::from_mode(0o600))?;
        }
        Ok(())
    }
}

fn title(a: &ServerAccount) -> String {
    match &a.mail {
        Some(m) => format!("{} ({m})", a.label),
        None => a.label.clone(),
    }
}

/// Rückgabe 0 = alle angemeldet.
pub fn login(dirs: &Dirs, spec: &LoginSpec, input: &mut impl BufRead) -> i32 {
    let l = |de: &'static str, en: &'static str| if spec.english { en } else { de };
    println!("{}\n", l("Agent Deck: Anmeldungen werden geprüft …", "Agent Deck: Checking sign-ins …"));
    if !shell(FOUND, &[]).status().is_ok_and(|s| s.success()) {
        println!("{}", l("Claude Code ist auf dem Server nicht zu finden (REMOTE_CLAUDE_MISSING).", "Claude Code was not found on the server (REMOTE_CLAUDE_MISSING)."));
        println!("{}", l("In den Einstellungen des Decks unter „Server“ lässt es sich installieren.", "You can install it in the deck's settings under “Server”."));
        return 1;
    }
    let list: Vec<ServerAccount> = spec.accounts.iter().map(|a| accounts::known(dirs, &spec.deck, a)).collect();
    let state = accounts::logins(dirs, &list, unix_now());
    let open: Vec<(&ServerAccount, bool)> = list.iter().zip(&state).filter(|(_, s)| s.wants_login(unix_now())).map(|(a, s)| (a, s.state == LoginState::SignedIn)).collect();
    if open.is_empty() {
        println!("{}", l("Alle Konten sind angemeldet.", "All accounts are signed in."));
        return 0;
    }
    let pages = pages_dir(dirs, &spec.run);
    if let Some(d) = &pages {
        let _ = fs::create_dir_all(d);
    }
    let mut failed: Vec<&str> = Vec::new();
    for (i, (a, valid)) in open.iter().enumerate() {
        println!("── {} {} {} {}: {}\n", l("Konto", "Account"), i + 1, l("von", "of"), open.len(), title(a));
        if one(dirs, spec, a, *valid, input) {
            println!("\n✓ {} {}\n", a.label, l("ist angemeldet.", "is signed in."));
        } else {
            failed.push(&a.label);
        }
    }
    if let Some(d) = &pages {
        let _ = fs::remove_dir_all(d);
    }
    if failed.is_empty() {
        println!("{}", l("Fertig. Alle Konten sind angemeldet.", "Done. All accounts are signed in."));
        return 0;
    }
    println!("{} {}", l("Noch nicht angemeldet:", "Not signed in yet:"), failed.join(", "));
    1
}

/// `valid` = die Anmeldung gilt noch und wird nur erneuert.
fn one(dirs: &Dirs, spec: &LoginSpec, a: &ServerAccount, valid: bool, input: &mut impl BufRead) -> bool {
    let l = |de: &'static str, en: &'static str| if spec.english { en } else { de };
    let Some(place) = accounts::place_of(dirs, a) else { return false };
    if let Err(e) = accounts::ensure(dirs, a) {
        println!("REMOTE_ACCOUNT_DIR_FAILED: {e}");
        return false;
    }
    let kept = valid.then(|| Kept::of(dirs, &place)).flatten();
    let dir = accounts::config_dir(dirs, &place).map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
    let pages = pages_dir(dirs, &spec.run).filter(|d| d.is_dir());
    let exe = std::env::current_exe().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
    for attempt in 1..=TRIES {
        let mut c = shell(LOGIN, &[&dir, a.mail.as_deref().unwrap_or(""), if pages.is_some() { &exe } else { "" }]);
        if let Some(d) = &pages {
            c.env(ENV_PAGES, d.join("pages"));
        }
        let _ = c.status();
        let state = accounts::states(dirs, std::slice::from_ref(a), &[Some(place.clone())], unix_now())[0].state;
        if state == LoginState::SignedIn {
            return true;
        }
        if state == LoginState::Other {
            println!("\n{} {}.", l("Im Browser war ein anderes Konto angemeldet. Gebraucht wird", "The browser was signed in to another account. Needed is"), title(a));
            println!("{}", l("Dort bitte abmelden oder das Konto wechseln.", "Please sign out there or switch accounts."));
            sign_out(dirs, &place);
            if let Some(Err(e)) = kept.as_ref().map(Kept::put_back) {
                println!("REMOTE_LOGIN_RESTORE_FAILED: {:?}", e.kind());
            }
        } else {
            println!("\n{}", l("Das hat nicht geklappt.", "That did not work."));
        }
        if attempt < TRIES {
            print!("{} ", l("Eingabetaste: noch einmal. S und Eingabetaste: überspringen.", "Enter: try again. S and Enter: skip."));
            let _ = std::io::stdout().flush();
            let mut answer = String::new();
            if input.read_line(&mut answer).unwrap_or(0) == 0 || answer.trim().eq_ignore_ascii_case("s") {
                break;
            }
        }
    }
    kept.is_some() && accounts::states(dirs, std::slice::from_ref(a), &[Some(place)], unix_now())[0].state == LoginState::SignedIn
}

/// So ruft `claude` seinen „Browser“ auf: mit der Adresse der Anmeldeseite.
pub fn note_page(url: &str) -> i32 {
    let Some(path) = std::env::var_os(ENV_PAGES) else { return 1 };
    let file = fs::OpenOptions::new().append(true).create(true).open(path);
    i32::from(file.and_then(|mut f| writeln!(f, "{url}")).is_err())
}

/// `deck-server login-pages <Durchgang>`: gibt jede Anmeldeseite aus, bis der Durchgang
/// vorbei oder die Verbindung zu ist.
pub fn pages(dirs: &Dirs, run: &str) -> i32 {
    let Some(dir) = pages_dir(dirs, run) else { return 2 };
    let left = dir.clone();
    std::thread::spawn(move || {
        let _ = std::io::stdin().read_to_end(&mut Vec::new());
        // Das Fenster ist zu, vielleicht mitten im Durchgang.
        let _ = fs::remove_dir_all(left);
        std::process::exit(0);
    });
    let (begin, mut seen, mut sent) = (Instant::now(), false, 0);
    while begin.elapsed() < Duration::from_secs(3600) {
        seen |= dir.is_dir();
        if seen && !dir.is_dir() {
            break;
        }
        let text = fs::read_to_string(dir.join("pages")).unwrap_or_default();
        let whole = text.rfind('\n').map_or(0, |i| i + 1);
        for url in text.get(sent..whole).unwrap_or("").lines() {
            println!("{PAGE_MARK}{url}");
        }
        sent = sent.max(whole);
        std::thread::sleep(Duration::from_millis(200));
    }
    0
}
