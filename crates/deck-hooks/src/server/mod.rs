//! `deck-server`: der Teil des Decks, der auf dem Linux-Server läuft
//! (`deck_core::remote`). Kein Dienst, kein offener Port: jeder Aufruf kommt über die
//! ssh-Verbindung des Nutzers.
//!
//! | Aufruf | Zweck |
//! |---|---|
//! | `attach <spec>` | Sitzung in `tmux` anlegen oder sich an die laufende hängen |
//! | `run <name>` | läuft in der Sitzung: startet `claude` |
//! | `feed` | meldet Zustände und Transcripts über stdout, bis stdin endet |
//! | `login <angaben>` | führt durch alle fehlenden Anmeldungen (`login-pages`: gibt dem Laptop die Seiten) |
//! | `boot` | nach einem Neustart des Servers: offene Sessions fortsetzen (systemd) |
//! | `sync-look`, `sync-put`, `sync-plugins` | Regeln, Einstellungen und Erinnerungen abgleichen |
//! | `repos` | dieselben Repos wie auf dem Laptop, auf dem Stand von origin |
//! | `laptop <befehl>` | Arbeit vom Laptop holen, im Chat als `deck-laptop` |
//! | `chat <befehl>` | Chats auf Laptop und Server schreiben einander, im Chat als `deck-chat` |
//! | `bring <kennung>` | die Antwort des Laptops darauf |
//! | `git <aufruf>` | git für das Aufräumen der worktrees |
//! | `worker <befehl>` | Arbeiter ohne Fenster, im Chat als `deck-worker` |
//! | `known`, `receive` | ein Chat zieht vom Laptop hierher um |
//! | `paste <name>` | ein Bild (stdin) in die Eingabe von Claude legen |
//!
//! Alles liegt unter `~/.local/share/agent-deck`: `bin/<Fassung>`, `sessions/<name>` mit
//! `spec.json`, `settings.json` und `state/` für die Hooks. Je Sitzung ein eigener
//! Zustandsordner: so erbt kein Agent etwas von einem früheren im selben Slot.

pub mod accounts;
pub mod boot;
pub mod chats;
pub mod costs;
pub mod feed;
pub mod git;
pub mod laptop;
pub mod login;
pub mod moving;
pub mod outbox;
pub mod paste;
pub mod ports;
pub mod processes;
mod relay;
pub mod repos;
pub mod run;
pub mod session;
pub mod sync;
pub mod tmux;
pub mod watch;
pub mod workers;

use std::path::{Path, PathBuf};

use deck_core::remote::launch;

/// Die Ordner auf dem Server.
#[derive(Debug, Clone)]
pub struct Dirs {
    pub home: PathBuf,
}

impl Dirs {
    pub fn from_env() -> Option<Dirs> {
        let home = PathBuf::from(std::env::var_os("HOME")?);
        home.is_absolute().then_some(Dirs { home })
    }

    pub fn base(&self) -> PathBuf {
        self.home.join(launch::BASE)
    }

    pub fn sessions(&self) -> PathBuf {
        self.base().join("sessions")
    }

    pub fn session(&self, name: &str) -> PathBuf {
        self.sessions().join(name)
    }

    pub fn state(&self, name: &str) -> PathBuf {
        self.session(name).join("state")
    }

    /// Pfade im Ordner eines Kontos auf den gemeinsamen Ort `~/.claude` umschreiben: nur den
    /// kennt der Spiegel, und unter jedem Konto ist es dieselbe Datei.
    pub fn shared_paths(&self, text: &str) -> String {
        let root = format!("{}/", accounts::root(self).to_string_lossy());
        let main = self.home.join(".claude").to_string_lossy().into_owned();
        let mut parts = text.split(&root);
        let mut out = parts.next().unwrap_or_default().to_string();
        for p in parts {
            match p.find('/') {
                Some(at) => out.extend([main.as_str(), &p[at..]]),
                None => out.extend([root.as_str(), p]),
            }
        }
        out
    }

    /// Namen aller Sitzungen dieses Decks (`deck` = Kennung, leer = alle Decks).
    pub fn names(&self, deck: &str) -> Vec<String> {
        let prefix = if deck.is_empty() { String::new() } else { format!("{deck}-") };
        let mut out: Vec<String> = std::fs::read_dir(self.sessions())
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with(&prefix) && deck_core::remote::slots::valid_name(n))
            .collect();
        out.sort();
        out
    }
}

/// Ordner dieses Programms; daneben liegen `deck-report` und `deck-statusline`.
pub fn own_bin() -> Option<PathBuf> {
    std::env::current_exe().ok()?.parent().map(Path::to_path_buf)
}
