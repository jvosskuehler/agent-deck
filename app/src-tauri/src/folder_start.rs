//! Sessions in anderen Ordnern (das Menü der ＋-Karte, `plus_menu.rs`): neu starten oder
//! fortsetzen, Ordner anheften und lösen. Jede Session kommt in die eine Reihe, die es
//! schon gibt (`Deck::block_here`), und läuft dort in ihrem Ordner. Eigene Reihen je
//! Ordner lagen als zweites Raster über dem ersten, und Karten und Fenster standen in
//! verschiedener Reihenfolge.

use std::path::Path;

use deck_core::account_rules;
use deck_core::accounts;
use deck_core::agent_flags::{flags, valid_session};
use deck_core::config::WINDOWS;
use deck_core::restore::Env;
use deck_core::start_folders::{self, folder_name};

use crate::applog::note;
use crate::deck::Deck;

impl Deck {
    /// Die Reihe für eine Session in `folder`: die gerade benutzte, sonst die Heimat, sonst
    /// die erste. Gibt es noch keine (kein brauchbarer Repos-Ordner), eine über `folder`.
    fn row_for_start(&mut self, folder: &str) -> Option<String> {
        if let Some(win) = self.block_here() {
            return Some(win);
        }
        let free = WINDOWS.iter().find(|w| !self.store.bindings.contains_key(**w) && !self.wt.has(w))?;
        self.wt.open_repo(free, folder);
        self.store.bindings.insert(free.to_string(), folder_name(folder));
        self.store.save_bindings();
        Some(free.to_string())
    }

    /// Menü der ＋-Karte: neue Session in `folder` und in der Umgebung `env`, mit Modell,
    /// Effort und Konto wie das ＋.
    pub fn start_in(&mut self, env: Env, folder: &str, now: f64) {
        if !Path::new(folder).is_dir() {
            note(format!("Neue Session: Ordner {folder} fehlt"));
            return;
        }
        if !self.can_start(env, folder) {
            note(format!("Neue Session: Ordner {folder} ist unter {} nicht zu öffnen", env.label()));
            return;
        }
        let Some(win) = self.row_for_start(folder) else { return };
        let model = self.chosen_model();
        let args = flags(None, model.as_deref(), self.chosen_effort(), None);
        let accounts = self.account_list();
        let start = self.start_account(&accounts);
        let account = self.launch_account(&start, &accounts);
        if let Some(slot) = self.wt.resume_agent(env, &win, "", Some(folder), &args, None, account.as_ref()) {
            self.forget_account_traces(&slot);
            let entry = if env != Env::Windows { self.wsl_account() } else { account_rules::fresh(&start) };
            self.started(&slot, folder, &win, entry, now);
        }
    }

    /// Der Ordner für eine neue Session ohne Wahl: der des Blocks, in dem auch das ＋
    /// startet, sonst der Repos-Ordner.
    pub fn default_folder(&self) -> Option<String> {
        self.block_here().and_then(|w| self.wt.folder(&w)).or_else(|| self.repos_root.as_ref().map(|p| p.to_string_lossy().into_owned()))
    }

    /// Menü der ＋-Karte: Session `sid` mit `claude --resume` in ihrem Ordner `cwd` (wie
    /// Claude ihn meldet, in WSL ein Linux-Pfad) fortsetzen. Ohne `--model`/`--effort`:
    /// die Session behält, womit sie lief. `env` = wo sie lief, nur dort liegt ihr Transcript.
    pub fn resume_session(&mut self, env: Env, sid: &str, cwd: &str, now: f64) {
        if !valid_session(sid) {
            return;
        }
        let Some(folder) = self.env_by(env).map(|e| e.to_windows(cwd)) else { return };
        // Im Spiegel des Servers entsteht ein Ordner erst, wenn ein Agent darin arbeitet.
        if env == Env::Remote {
            let _ = std::fs::create_dir_all(&folder);
        }
        if !Path::new(&folder).is_dir() {
            note(format!("Fortsetzen {sid}: Ordner {folder} fehlt"));
            return;
        }
        let Some(win) = self.row_for_start(&folder) else { return };
        let accounts = self.account_list();
        let start = self.start_account(&accounts);
        // Gehört die Session einem anderen Konto, fragte claude beim Fortsetzen nach. In WSL
        // gibt es nur das Hauptkonto, dort gehört sie immer diesem.
        let copy = (env == Env::Windows && accounts::several(&accounts)).then(|| self.copy_for_target("neu", sid, None, Some(&folder), &start, &accounts)).flatten();
        let sid = copy.as_deref().unwrap_or(sid);
        let args = flags(Some(sid), None, None, None);
        let account = self.launch_account(&start, &accounts);
        let entry = if env != Env::Windows { self.wsl_account() } else { account_rules::fresh(&start) };
        if let Some(slot) = self.wt.resume_agent(env, &win, "", Some(&folder), &args, None, account.as_ref()) {
            self.acc.sessions.insert(slot.clone(), sid.to_string());
            self.started(&slot, &folder, &win, entry, now);
        }
    }

    /// Ein eben gestarteter Agent: Ordner fürs Wiederherstellen, Konto, Startmodus.
    pub(crate) fn started(&mut self, slot: &str, folder: &str, win: &str, account: Option<deck_core::accounts::SlotAccount>, now: f64) {
        self.note_started_in(slot, Some(folder), win);
        self.store.set_slot_account(slot, account);
        self.await_slot(slot, win, now);
    }

    pub fn pin_folder(&mut self, folder: &str) {
        if start_folders::pin(&mut self.store.settings, folder) {
            self.store.save_settings();
        }
    }

    pub fn unpin_folder(&mut self, folder: &str) {
        if start_folders::unpin(&mut self.store.settings, folder) {
            self.store.save_settings();
        }
    }
}
