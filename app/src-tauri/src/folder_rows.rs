//! Reihen je Ordner (das Menü der ＋-Karte, `plus_menu.rs`): eine Session in einem Ordner
//! starten oder fortsetzen, Ordner anheften und lösen, leere Reihen abräumen. Eine Reihe
//! ist ein Block über einem Ordner (`wt_hosts.json`); jede Session landet in der Reihe
//! ihres Ordners, die es dafür bei Bedarf neu gibt. Die Regel fürs Abräumen steht in
//! `deck_core::folder_rows`.

use std::path::Path;

use deck_core::account_rules;
use deck_core::accounts::MAIN;
use deck_core::agent_flags::{flags, valid_session};
use deck_core::config::WINDOWS;
use deck_core::start_folders::{self, folder_name, same_folder};

use crate::applog::note;
use crate::deck::{AwaitNew, Deck};

impl Deck {
    /// Die Reihe über `folder` (Windows-Pfad): die vorhandene oder eine neue unter dem
    /// ersten freien Buchstaben, mit dem Ordnernamen als Kopf. `None` = alle Buchstaben
    /// vergeben.
    pub fn row_for(&mut self, folder: &str, now: f64) -> Option<String> {
        let existing = self.wt.blocks().into_iter().find(|(_, f)| same_folder(f, folder)).map(|(w, _)| w);
        let win = match existing {
            Some(w) => w,
            None => {
                let free = WINDOWS.iter().find(|w| !self.store.bindings.contains_key(**w) && !self.wt.has(w))?;
                self.wt.open_repo(free, folder);
                self.rows.opened(free, now);
                free.to_string()
            }
        };
        let name = folder_name(folder);
        if self.store.bindings.get(&win) != Some(&name) {
            self.store.bindings.insert(win.clone(), name);
            self.store.save_bindings();
        }
        Some(win)
    }

    /// Menü der ＋-Karte: neue Session in `folder`, in dessen Reihe.
    pub fn start_in(&mut self, folder: &str, now: f64) {
        if !Path::new(folder).is_dir() {
            note(format!("Neue Session: Ordner {folder} fehlt"));
            return;
        }
        match self.row_for(folder, now) {
            Some(win) => self.create_agent(&win, now),
            None => note(format!("Neue Session in {folder}: keine Reihe mehr frei")),
        }
    }

    /// Menü der ＋-Karte: Session `sid` mit `claude --resume` in ihrem Ordner `cwd` (wie
    /// Claude ihn meldet, in WSL ein Linux-Pfad) fortsetzen. Ohne `--model`/`--effort`:
    /// die Session behält, womit sie lief.
    pub fn resume_session(&mut self, sid: &str, cwd: &str, now: f64) {
        if !valid_session(sid) {
            return;
        }
        let folder = self.env.to_windows(cwd);
        if !Path::new(&folder).is_dir() {
            note(format!("Fortsetzen {sid}: Ordner {folder} fehlt"));
            return;
        }
        let Some(win) = self.row_for(&folder, now) else {
            note(format!("Fortsetzen {sid}: keine Reihe mehr frei"));
            return;
        };
        let args = flags(Some(sid), None, None, None);
        // Die Liste liest nur die Transcripts des Hauptkontos, also läuft sie dort weiter.
        let account = self.launch_account(MAIN, &self.account_list());
        if let Some(slot) = self.wt.resume_agent(&win, "", Some(&folder), &args, None, account.as_ref()) {
            self.note_started_in(&slot, Some(&folder), &win);
            self.store.set_slot_account(&slot, account_rules::fresh(MAIN));
            self.acc.sessions.insert(slot.clone(), sid.to_string());
            self.await_new = Some(AwaitNew { win, slots: vec![slot.clone()], target: Some(slot), ts: now });
        }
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

    /// Reihen ohne Agent abräumen (`deck_core::folder_rows`). Belegt ist eine Reihe auch,
    /// solange ein Agent darin startet oder für das Fortsetzen gehalten wird.
    pub fn drop_empty_rows(&mut self, now: f64) {
        let held = self.held_for_resume();
        let rows: Vec<(String, bool)> = self
            .wt
            .blocks()
            .into_iter()
            .map(|(w, _)| {
                let busy = !self.wt.terminals(&w).is_empty() || self.wt.starting(&w) || held.iter().any(|s| Deck::letter(s) == w);
                (w, busy)
            })
            .collect();
        for w in self.rows.empty_rows(&rows, self.home_win.as_deref(), now) {
            note(format!("Reihe {w} ohne Agent: abgeräumt"));
            self.forget_window(&w);
        }
    }
}
