//! Einen Chat nach einem Neustart des Rechners wieder öffnen (`crate::restore`): wie das
//! Fortsetzen nach einem Absturz ([`WtHost::resume_agent`]), dazu versteckt für einen Chat
//! aus der Standby-Ablage und mit dem Arbeitsordner eines Agenten in WSL.

use super::*;

impl WtHost {
    /// Den Chat möglichst unter seinem alten Slot-Namen im Block `win` öffnen, im Ordner
    /// `cwd` (sonst dem des Blocks), mit der Flag-Zeile `args` und auf Wunsch einem ersten
    /// Prompt, unter dem Konto `account`. `hidden`: gleich wieder verstecken (er liegt in
    /// der Ablage; dafür muss er seinen Namen behalten, sonst geht er sichtbar auf).
    /// Liefert den Slot-Namen, `None` = nicht gestartet.
    #[allow(clippy::too_many_arguments)]
    pub fn reopen_agent(
        &mut self,
        env: Env,
        win: &str,
        prefer: &str,
        cwd: Option<&str>,
        args: &str,
        prompt: Option<&str>,
        account: Option<&LaunchAccount>,
        hidden: bool,
    ) -> Option<String> {
        if !self.can_open(env, prefer) {
            return None;
        }
        let block = self.folder(win)?;
        let taken = self.taken_but(win, Some(prefer));
        let fits = wt::split_slot(prefer).is_some_and(|(w, _)| w == win) && !taken.iter().any(|t| t == prefer);
        let name = if fits { prefer.to_string() } else { wt::next_slot(win, &taken) };
        let folder = self.reopen_folder(env, cwd).unwrap_or(block);
        let mut argv = match wt::claude_argv(None, Some(args)) {
            Ok(a) => a,
            Err(e) => {
                note(format!("wt_host.reopen {name}: Argumente unbrauchbar ({e})"));
                return None;
            }
        };
        argv.extend(prompt.map(String::from));
        self.reattach = Some(prefer.to_string());
        if !hidden || !fits {
            self.open_agent(env, win, &name, &folder, &argv, account);
        } else {
            self.open_hidden(env, win, &name, &folder, &argv, account);
        }
        self.reattach = None;
        Some(name)
    }

    /// Lebt unter dem Namen ein Agent oder ist einer angefordert (Reserve, Neustart eingeschlossen)?
    pub fn name_in_use(&mut self, slot: &str) -> bool {
        let win: String = slot.chars().take(1).collect();
        self.terminals(&win).iter().any(|t| t == slot) || self.pending.contains_key(slot) || self.reserve.is(slot) || self.restarts.contains_key(slot)
    }

    /// Der Arbeitsordner für den Start: unter Windows nur, wenn es ihn gibt. In WSL zählt,
    /// dass er in der Distro liegt; nachsehen ginge erst, wenn die Distro läuft.
    pub(super) fn reopen_folder(&self, env: Env, cwd: Option<&str>) -> Option<String> {
        let cwd = cwd.filter(|c| !c.trim().is_empty())?;
        if let Some(l) = self.setup.remote.as_ref().filter(|_| env == Env::Remote) {
            return l.remote.to_linux(cwd).map(|_| cwd.to_string());
        }
        match self.setup.wsl_for(env) {
            Some(l) => l.wsl.to_linux(cwd).map(|_| cwd.to_string()),
            None => std::path::Path::new(cwd).is_dir().then(|| cwd.to_string()),
        }
    }

    /// Ein Agentenfenster öffnen und gleich verstecken, unter dem Vorhang über dem Monitor
    /// des Blocks: der Host kachelt es nicht (es steht in der Ablage), und den Fokus
    /// bekommt das Fenster zurück, das ihn vorher hatte.
    fn open_hidden(&mut self, env: Env, win: &str, name: &str, folder: &str, argv: &[String], account: Option<&LaunchAccount>) {
        note(format!("Agent {name}: wird versteckt geöffnet (Ablage)"));
        let (spot, _, _) = self.next_spot(win);
        let target = spot.as_ref().map(|(_, r)| *r);
        self.pending.insert(name.to_string(), (self.clock)());
        self.closing.remove(name);
        self.remember_env(name, env);
        let line = self.window_line(env, name, folder, argv, spot.as_ref().map(|(sp, _)| sp), account);
        let (launcher, d, hold, shelf) = (self.fx.launcher.clone(), self.fx.desktop.clone(), self.frame_hold.clone(), self.parked_now.clone());
        let name = name.to_string();
        self.worker.run(move || {
            let d = d.as_ref();
            let front = d.foreground().map(|w| w.hwnd);
            under_curtain(d, target, &hold, |wait| {
                if !launcher.launch(&line) {
                    note(format!("Agent {name}: Fenster nicht gestartet"));
                    return;
                }
                let pause = |t: Duration| match wait {
                    Some(w) => w(t),
                    None => std::thread::sleep(t),
                };
                // Vom Nutzer inzwischen zurückgeholt? Dann bleibt es zu sehen. Beim Start kann
                // die Ablage ihren Bestand noch nicht gemeldet haben: das heißt nicht zurückgeholt.
                let was_parked = std::cell::Cell::new(false);
                let still_parked = || {
                    let parked = shelf.read().is_ok_and(|p| p.contains(&name));
                    was_parked.set(was_parked.get() || parked);
                    parked || !was_parked.get()
                };
                restart::hide_when_open(d, &name, front, &pause, &still_parked);
            });
        });
    }
}
