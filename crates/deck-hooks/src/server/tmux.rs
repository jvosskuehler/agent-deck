//! `tmux`, mit eigenem Socket und eigener Konfiguration: die Sitzungen des Decks stehen
//! nie zwischen den eigenen des Nutzers, und seine `~/.tmux.conf` gilt hier nicht.

use std::path::PathBuf;
use std::process::{Command, Stdio};

use super::Dirs;
use super::processes::{self, Process};

const SOCKET: &str = "agent-deck";
/// Man soll von `tmux` nichts merken: keine Leiste, keine Vorsatztaste (Strg+B gehört
/// Claude), Mausrad blättert, Kopieren landet über OSC 52 in der Zwischenablage.
/// Wer hochgeblättert hat und tippt, schreibt Claude und landet wieder unten (`Any`), wie in
/// jedem Terminal; Klicks lassen die Stelle stehen. Ohne `focus-events off` zählte auch ein
/// Fensterwechsel als Taste. Der Rechtsklick öffnete sonst ein Menü von `tmux`.
/// `hyperlinks`, `sync`: sonst fehlen Links, und das Fenster zeigt halb gezeichnete Bilder.
/// `escape-time`: Windows schickt Tastenfolgen in Stücken; zu kurz, und aus Shift+Tab wird Esc.
const CONF: &str = r#"set -g status off
set -g prefix None
set -g prefix2 None
unbind -q -a -T prefix
set -g mouse on
set -g history-limit 50000
set -sg escape-time 150
set -g focus-events off
set -g set-clipboard on
set -g default-terminal "tmux-256color"
set -gq allow-passthrough on
set -sq extended-keys on
set -asq terminal-features ",*:RGB:clipboard:extkeys:focus:title:hyperlinks:sync"
set -g window-size latest
set -g destroy-unattached off
set -g detach-on-destroy on
set -g remain-on-exit off
set -g mode-keys emacs
unbind -q -n MouseDown3Pane
unbind -q -n M-MouseDown3Pane
unbind -q -a -T copy-mode
unbind -q -a -T copy-mode-vi
bind -T copy-mode WheelUpPane { select-pane ; send-keys -X -N 5 scroll-up }
bind -T copy-mode WheelDownPane { select-pane ; send-keys -X -N 5 scroll-down }
bind -T copy-mode MouseDrag1Pane { select-pane ; send-keys -X begin-selection }
bind -T copy-mode MouseDragEnd1Pane { send-keys -X copy-pipe-and-cancel }
bind -T copy-mode DoubleClick1Pane { select-pane ; send-keys -X select-word ; run-shell -d 0.3 ; send-keys -X copy-pipe-and-cancel }
bind -T copy-mode TripleClick1Pane { select-pane ; send-keys -X select-line ; run-shell -d 0.3 ; send-keys -X copy-pipe-and-cancel }
bind -T copy-mode MouseDown1Pane select-pane
bind -T copy-mode MouseUp1Pane select-pane
bind -T copy-mode MouseDown3Pane select-pane
bind -T copy-mode MouseUp3Pane select-pane
bind -T copy-mode Any { send-keys -X cancel ; send-keys }
"#;

pub struct Tmux {
    conf: PathBuf,
}

impl Tmux {
    /// Schreibt die Konfiguration, wenn sie fehlt oder veraltet ist.
    pub fn new(dirs: &Dirs) -> Tmux {
        let conf = dirs.base().join("tmux.conf");
        if std::fs::read_to_string(&conf).ok().as_deref() != Some(CONF) {
            let _ = std::fs::create_dir_all(dirs.base());
            let _ = deck_core::paths::atomic_write(&conf, CONF.as_bytes());
            // Ein laufender tmux-Server liest sie sonst erst nach dem Ende aller Sitzungen.
            Tmux { conf: conf.clone() }.quiet(&["source-file", &conf.to_string_lossy()]);
        }
        Tmux { conf }
    }

    pub fn command(&self) -> Command {
        let mut c = Command::new("tmux");
        c.args(["-u", "-L", SOCKET, "-f"]).arg(&self.conf);
        // Aus einer fremden tmux-Sitzung heraus verweigerte tmux das Anhängen.
        c.env_remove("TMUX");
        c
    }

    fn quiet(&self, args: &[&str]) -> bool {
        self.command().args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
    }

    pub fn has(&self, name: &str) -> bool {
        self.quiet(&["has-session", "-t", &format!("={name}")])
    }

    pub fn kill(&self, name: &str) {
        self.quiet(&["kill-session", "-t", &format!("={name}")]);
    }

    /// Alles, was in dieser Sitzung läuft.
    pub fn family(&self, name: &str) -> Vec<Process> {
        let out = self.command().args(["list-panes", "-s", "-t", &format!("={name}"), "-F", "#{pane_pid}"]).stdin(Stdio::null()).stderr(Stdio::null()).output();
        let roots: Vec<u32> = out.map(|o| String::from_utf8_lossy(&o.stdout).lines().filter_map(|l| l.trim().parse().ok()).collect()).unwrap_or_default();
        processes::family(&roots)
    }

    /// Text wie aus der Zwischenablage einfügen (`-p`: als Einfügen gekennzeichnet, so
    /// erkennt Claude einen Pfad als Bild).
    pub fn paste(&self, name: &str, text: &str) -> bool {
        let (buffer, pane) = (format!("deck-{name}"), format!("={name}:"));
        // Hochgeblättert sähe man das Eingefügte nicht; ist nichts zu beenden, meldet tmux das nur.
        self.quiet(&["send-keys", "-t", &pane, "-X", "cancel"]);
        self.quiet(&["set-buffer", "-b", &buffer, "--", text]) && self.quiet(&["paste-buffer", "-d", "-p", "-b", &buffer, "-t", &pane])
    }

    pub fn list(&self) -> Vec<String> {
        let out = self.command().args(["list-sessions", "-F", "#{session_name}"]).stdin(Stdio::null()).stderr(Stdio::null()).output();
        out.map(|o| String::from_utf8_lossy(&o.stdout).lines().map(String::from).collect()).unwrap_or_default()
    }

    /// Eine Sitzung ohne Betrachter starten; `argv` läuft darin ohne Shell dazwischen.
    pub fn start(&self, name: &str, argv: &[String]) -> bool {
        let ok = self
            .command()
            .args(["new-session", "-d", "-s", name, "-x", "160", "-y", "45"])
            .args(argv)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        // Zwei zugleich (Fenster und `boot`): der zweite findet sie schon vor.
        ok || self.has(name)
    }
}
