//! Die Laptop-Seite der Brücke zwischen den Chats (`deck_core::chats`), gemeinsam für
//! `deck-chat.exe` und die Verbindung zum Server (`remote::hub::chats`).

use std::collections::HashMap;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;

use deck_core::chats::roster::{Running, running};
use deck_core::text::shell_path;
use deck_win::proc_env::command_line;
use deck_win::procs::process_start;

use crate::worker::real::CREATE_NO_WINDOW;

/// Merkt sich Kommandozeilen: sie ändern sich nie, und gefragt wird im Sekundentakt.
#[derive(Default)]
pub struct Lines(HashMap<(u32, u64), String>);

impl Lines {
    pub fn here(&mut self, claude_dir: &Path, state_dir: &Path) -> Vec<Running> {
        let seen = std::cell::RefCell::new(HashMap::new());
        let all = running(claude_dir, &[state_dir.to_path_buf()], &|pid| {
            let key = (pid, process_start(pid)?);
            let line = self.0.get(&key).cloned().or_else(|| command_line(pid, key.1)).unwrap_or_default();
            seen.borrow_mut().insert(key, line.clone());
            Some(line)
        });
        self.0 = seen.into_inner();
        all
    }
}

/// `deck-worker.exe` für Aufträge vom Server; `bin` = Programmordner des Decks.
pub fn deck_worker(bin: &Path) -> Command {
    let mut c = Command::new(bin.join("deck-worker.exe"));
    c.creation_flags(CREATE_NO_WINDOW);
    c
}

/// Wie ein Chat auf dem Laptop `deck-chat` aufruft; `bin` = Programmordner des Decks.
pub fn command(bin: &Path) -> String {
    shell_path(&bin.join("deck-chat.exe").to_string_lossy())
}
