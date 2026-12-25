//! `deck-remote`: steht im Terminal-Fenster eines Agenten, der auf einem Server läuft.
//!
//! * `deck-remote <spec>`: Herkunftsmarke schreiben (wie `deck-wsl`), dann per ssh an die
//!   Sitzung hängen. Reißt die Verbindung, arbeitet der Agent dort weiter, und dieses
//!   Fenster verbindet sich von selbst wieder.
//! * `deck-remote key|install|login <server> [<datei>] [--spec=…]`: die drei Schritte der Einrichtung, bei denen
//!   ein Mensch etwas eingibt; `<datei>` entsteht, wenn der Schritt vorbei ist.

use std::process::{Command, ExitCode};
use std::time::{Duration, Instant};

use base64::Engine as _;
use deck_core::remote::accounts::LoginCall;
use deck_core::remote::host::Host;
use deck_core::remote::launch::{EXIT_LOST, EXIT_MISSING, EXIT_SSH, WindowSpec, decode, retry_after, ssh_exit};
use deck_services::remote::sign_in;
use deck_services::remote::ssh::ssh_exe;
use windows::Win32::Foundation::WAIT_TIMEOUT;
use windows::Win32::System::Console::{CONSOLE_MODE, GetConsoleMode, GetStdHandle, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, SetConsoleCtrlHandler, SetConsoleMode};
use windows::Win32::System::Threading::{CreateMutexW, WaitForSingleObject};
use windows::core::HSTRING;

const SHOW_ERROR_S: u64 = 30;
/// Ab dann zählt eine Verbindung als gelungen.
const STABLE: Duration = Duration::from_secs(30);
/// So oft hintereinander darf eine Sitzung gleich wieder weg sein.
const LOST_MAX: u32 = 5;
/// So lange darf das Kopieren der Programme dauern (Versuche zu 2 s).
const MISSING_MAX: u32 = 120;
/// So lange darf der vorige Starter derselben Sitzung noch zumachen.
const HANDOVER_MS: u32 = 2000;
/// Was ein abgerissenes `tmux` im Fenster zurücklässt: Zweitbild, Maus, Einfügemodus.
const RESET: &str = "\x1b[?1049l\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1006l\x1b[?1004l\x1b[?2004l\x1b[>4m\x1b[<u\x1b[?25h\x1b[0m\r\n";

struct Texts {
    english: bool,
}

impl Texts {
    fn say(&self, de: &str, en: &str) {
        println!("Agent Deck: {}", if self.english { en } else { de });
    }

    fn fail(&self, de: &str, en: &str) -> ExitCode {
        self.say(de, en);
        std::thread::sleep(Duration::from_secs(SHOW_ERROR_S));
        ExitCode::from(1)
    }
}

/// Eingabe- und Ausgabemodus der Konsole; ssh stellt sie um und bei einem Abriss nicht immer zurück.
struct Modes([Option<CONSOLE_MODE>; 2]);

impl Modes {
    fn read() -> Modes {
        Modes([STD_INPUT_HANDLE, STD_OUTPUT_HANDLE].map(|h| {
            let mut m = CONSOLE_MODE::default();
            // SAFETY: Handle dieses Prozesses, `m` lebt über den Aufruf.
            unsafe { GetStdHandle(h).ok().filter(|h| GetConsoleMode(*h, &mut m).is_ok()) }.map(|_| m)
        }))
    }

    fn restore(&self) {
        for (h, m) in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE].into_iter().zip(self.0) {
            if let Some(m) = m {
                // SAFETY: wie oben.
                let _ = unsafe { GetStdHandle(h).and_then(|h| SetConsoleMode(h, m)) };
            }
        }
    }
}

/// Ist dieser Prozess der einzige Starter der Sitzung? Starten mehrere `wt.exe` zugleich ohne
/// laufendes Terminal, führt Windows Terminal einen Auftrag doppelt aus; der zweite Starter
/// hängte sonst den ersten vom Server ab. Der Mutex bleibt bis zum Prozessende.
fn only_starter(name: &str) -> bool {
    let name = HSTRING::from(format!("Local\\agent-deck-remote-{name}"));
    // SAFETY: `name` lebt über den Aufruf; das Handle wird absichtlich nie geschlossen.
    match unsafe { CreateMutexW(None, false, &name) } {
        Ok(h) => unsafe { WaitForSingleObject(h, HANDOVER_MS) != WAIT_TIMEOUT },
        Err(_) => true,
    }
}

fn window(spec: &WindowSpec) -> ExitCode {
    let t = Texts { english: spec.server.english };
    if !only_starter(&spec.server.name) {
        return ExitCode::SUCCESS;
    }
    let pid = std::process::id();
    let created = deck_win::procs::process_start(pid).unwrap_or(0);
    let marker = std::path::Path::new(&spec.state).join(format!("{}.wtpid", spec.slot));
    let body = serde_json::json!({"pid": pid, "created": created, "slot": spec.slot}).to_string();
    // Die Marke ZUERST: an ihr erkennt das Deck, dass der Slot lebt.
    if deck_core::paths::atomic_write(&marker, body.as_bytes()).is_err() {
        return t.fail("Zustandsdatei nicht schreibbar", "State file is not writable");
    }
    let Some(argv) = spec.ssh_argv() else { return t.fail("Startangaben unlesbar", "Unreadable start arguments") };
    let modes = Modes::read();
    let (mut tries, mut lost, mut missing) = (0, 0, 0);
    loop {
        let began = Instant::now();
        let code = match Command::new(ssh_exe()).args(&argv).status() {
            Ok(s) => ssh_exit(s.code()),
            Err(_) => return t.fail("Das ssh von Windows fehlt (Einstellungen > Optionale Features > OpenSSH-Client)", "Windows' ssh is missing (Settings > Optional features > OpenSSH client)"),
        };
        if began.elapsed() > STABLE {
            (tries, lost, missing) = (0, 0, 0);
        }
        let wait = match code {
            0 => return ExitCode::SUCCESS,
            EXIT_SSH => {
                modes.restore();
                print!("{RESET}");
                let s = retry_after(tries);
                tries += 1;
                t.say(
                    &format!("Keine Verbindung zum Server, nächster Versuch in {s} s."),
                    &format!("No connection to the server, next try in {s} s."),
                );
                t.say("Was dort schon läuft, arbeitet weiter.", "Whatever is running there keeps working.");
                s
            }
            EXIT_MISSING | 126 if missing < MISSING_MAX => {
                if missing == 0 {
                    t.say("Der Server wird vorbereitet …", "Preparing the server …");
                }
                missing += 1;
                2
            }
            EXIT_LOST if lost < LOST_MAX => {
                modes.restore();
                print!("{RESET}");
                lost += 1;
                t.say("Die Sitzung auf dem Server war weg, sie wird fortgesetzt …", "The session on the server was gone, resuming it …");
                retry_after(lost)
            }
            _ => {
                modes.restore();
                print!("{RESET}");
                return t.fail(
                    &format!("Die Sitzung auf dem Server ließ sich nicht öffnen (Code {code})."),
                    &format!("Could not open the session on the server (code {code})."),
                );
            }
        };
        std::thread::sleep(Duration::from_secs(wait));
    }
}

fn ssh(host: &Host, tty: bool, command: &str) -> bool {
    Command::new(ssh_exe()).args(host.ssh_args(tty, false)).arg(command).status().is_ok_and(|s| s.success())
}

/// Öffentlicher Schlüssel des Nutzers als `<Art> <Base64>`; ohne einen wird einer angelegt.
fn public_key() -> Option<String> {
    let dir = std::path::PathBuf::from(std::env::var_os("USERPROFILE")?).join(".ssh");
    let read = || {
        ["id_ed25519.pub", "id_ecdsa.pub", "id_rsa.pub"].iter().find_map(|f| {
            let text = std::fs::read_to_string(dir.join(f)).ok()?;
            let mut p = text.split_whitespace();
            let (kind, key) = (p.next()?, p.next()?);
            let plain = kind.chars().all(|c| c.is_ascii_alphanumeric() || "-@.".contains(c));
            (plain && base64::engine::general_purpose::STANDARD.decode(key).is_ok()).then(|| format!("{kind} {key}"))
        })
    };
    if let Some(k) = read() {
        return Some(k);
    }
    std::fs::create_dir_all(&dir).ok()?;
    let gen_exe = ssh_exe().with_file_name("ssh-keygen.exe");
    Command::new(gen_exe).args(["-q", "-t", "ed25519", "-N", "", "-C", "agent-deck", "-f"]).arg(dir.join("id_ed25519")).status().ok().filter(|s| s.success())?;
    read()
}

fn key(host: &Host, t: &Texts) -> bool {
    let Some(k) = public_key() else {
        t.say("Es ließ sich kein Schlüssel anlegen.", "Could not create a key.");
        return false;
    };
    t.say("Fragt der Server, ob du ihm vertraust, antworte mit yes.", "If you are asked whether to trust the server, answer yes.");
    t.say("Danach einmal das Kennwort für den Server eingeben.", "Then enter the server password once.");
    // `sh -c`: die Login-Shell dort kann auch fish sein.
    ssh(host, false, &format!("sh -c 'umask 077; mkdir -p ~/.ssh; f=~/.ssh/authorized_keys; grep -qF \"{k}\" $f 2>/dev/null || {{ echo; echo \"{k} agent-deck\"; }} >> $f'"))
}

fn main() -> ExitCode {
    // Strg+C gehört dem Agenten auf dem Server, nicht diesem Wartenden.
    // SAFETY: kein Handler, nur „Strg+C ignorieren“ für diesen Prozess.
    let _ = unsafe { SetConsoleCtrlHandler(None, true) };
    let args: Vec<String> = std::env::args().skip(1).collect();
    let t = Texts { english: args.iter().any(|a| a == "--english") };
    let host = args.get(1).and_then(|h| Host::parse(h).ok());
    let ok = match (args.first().map(String::as_str), host) {
        (Some("key"), Some(h)) => key(&h, &t),
        (Some("install"), Some(h)) => {
            t.say("Claude Code wird auf dem Server installiert, das dauert etwa eine Minute …", "Installing Claude Code on the server, this takes about a minute …");
            ssh(&h, true, "bash -lc 'set -o pipefail; curl -fsSL https://claude.ai/install.sh | bash'")
        }
        (Some("login"), Some(h)) => match args.iter().find_map(|a| decode::<LoginCall>(a.strip_prefix("--spec=")?)) {
            Some(c) => sign_in::run(&h, &c.program, &c.login),
            None => false,
        },
        (Some(raw), None) => {
            return match decode::<WindowSpec>(raw) {
                Some(s) => window(&s),
                None => t.fail("Startangaben unlesbar", "Unreadable start arguments"),
            };
        }
        _ => return t.fail("Aufruf: deck-remote <spec> | key|install|login <server>", "Usage: deck-remote <spec> | key|install|login <server>"),
    };
    // Das Einstellungsfenster wartet darauf, um neu zu prüfen.
    if let Some(done) = args.get(2).filter(|a| !a.starts_with("--")) {
        let _ = std::fs::write(done, "");
    }
    if ok {
        t.say("Fertig. Dieses Fenster schließt sich gleich.", "Done. This window closes in a moment.");
        std::thread::sleep(Duration::from_secs(2));
        ExitCode::SUCCESS
    } else {
        t.fail("Das hat nicht geklappt. Die Meldung darüber nennt den Grund.", "That did not work. The message above says why.")
    }
}
