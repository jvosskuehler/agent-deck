//! Einen Agenten starten oder fortsetzen: Name, Platz, Befehlszeile von `wt.exe`.

use super::*;

/// So lange wartet der Vorhang höchstens auf das Fenster eines neuen Agenten.
pub(super) const OPEN_WAIT: Duration = Duration::from_secs(5);

impl WtHost {
    /// Einen Agenten in einem eigenen Fenster `deck-<Slot>` im Ordner des Blocks öffnen.
    /// `args` ist die fertige Flag-Zeile (`agent_flags::flags`), `account` das Konto, unter
    /// dem er startet (`None` = Hauptkonto ohne weiteres). Liefert den Slot-Namen, `None` =
    /// nicht angenommen.
    pub fn create_agent(&mut self, win: &str, model: Option<&str>, args: Option<&str>, account: Option<&LaunchAccount>) -> Option<String> {
        let folder = self.folder(win)?;
        let name = wt::next_slot(win, &self.taken(win));
        let argv = match wt::claude_argv(model, args) {
            Ok(a) => a,
            Err(e) => {
                note(format!("wt_host.create {name}: Argumente unbrauchbar ({e})"));
                return None;
            }
        };
        if let Some(claimed) = self.claim_reserve(win, &folder, &argv, account) {
            return Some(claimed);
        }
        self.open_agent(self.default_env(), win, &name, &folder, &argv, account);
        Some(name)
    }

    /// Eine abgestürzte Session wieder öffnen: möglichst unter ihrem alten Slot-Namen, im
    /// Ordner `cwd` (falls es ihn gibt, sonst im Ordner des Blocks), mit der Flag-Zeile
    /// `args` und auf Wunsch einem ersten Prompt, unter dem Konto `account`, in der
    /// Umgebung `env`. Liefert den Slot-Namen, `None` = nicht gestartet.
    #[allow(clippy::too_many_arguments)]
    pub fn resume_agent(
        &mut self,
        env: Env,
        win: &str,
        prefer: &str,
        cwd: Option<&str>,
        args: &str,
        prompt: Option<&str>,
        account: Option<&LaunchAccount>,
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
                note(format!("wt_host.resume {name}: Argumente unbrauchbar ({e})"));
                return None;
            }
        };
        argv.extend(prompt.map(String::from));
        self.open_agent(env, win, &name, &folder, &argv, account);
        Some(name)
    }

    /// Ein Agentenfenster `deck-<name>` in `folder` öffnen, an seinem Platz im Raster.
    ///
    /// Unter dem Vorhang ([`Desktop::curtain`], dasselbe Standbild wie bei „alle nach
    /// vorn“): die liegenden rücken beiseite, das neue geht auf, alle bekommen ihre
    /// Kachel, erst dann geht der Vorhang weg. Man sieht den alten Block stehen und dann
    /// den neuen auf einmal, ohne Überlappen und ohne Nachruckeln.
    pub(super) fn open_agent(&mut self, env: Env, win: &str, name: &str, folder: &str, argv: &[String], account: Option<&LaunchAccount>) {
        note(format!("Agent {name}: wird geöffnet"));
        let name = name.to_string();
        let (spot, order, ahead) = self.next_spot(win);
        self.pending.insert(name.clone(), (self.clock)());
        // Der Name eines eben Geschlossenen: der neue Agent dahinter wird nicht geschlossen.
        self.closing.remove(&name);
        if let Some((sp, _)) = &spot {
            self.spots.insert(name.clone(), *sp);
        }
        let target = spot.as_ref().map(|(_, r)| *r);
        self.remember_env(&name, env);
        let line = self.window_line(env, &name, folder, argv, spot.as_ref().map(|(sp, _)| sp), account);
        self.screen.remove(win);
        if let Ok(mut q) = self.opens.lock() {
            q.push_back(OpenRequest { win: win.to_string(), name, line, target, order, ahead: ahead.len(), reserve: false });
        }
        let (launcher, d, hold, queue, parked) = (self.fx.launcher.clone(), self.fx.desktop.clone(), self.frame_hold.clone(), self.opens.clone(), self.parked_now.clone());
        self.worker.run(move || open::open_queued(d.as_ref(), launcher.as_ref(), &queue, &hold, &parked));
    }

    /// Kommandozeile für `wt.exe`: PowerShell mit `wt_agent.ps1`, bei Agenten in WSL
    /// `deck-wsl.exe` mit dem Ordner als Linux-Pfad (`deck_core::wsl_launch`). Das Konto
    /// reist in der Spec (`deck_core::wt_spec`); in WSL gibt es nur das Hauptkonto.
    pub(super) fn window_line(&self, env: Env, name: &str, folder: &str, argv: &[String], spot: Option<&wt::Spot>, account: Option<&LaunchAccount>) -> Vec<String> {
        let s = &self.setup;
        let state = s.state_dir.to_string_lossy();
        if let Some(l) = s.remote.as_ref().filter(|_| env == Env::Remote) {
            let cmd = l.command(name, &state, folder, argv, account.map(|a| a.id.as_str()), self.reattach.as_deref()).unwrap_or_else(|e| {
                note(format!("Agent {name}: {e}"));
                // Das Fenster sagt es dem Nutzer: ohne Angaben meldet der Starter den Fehler.
                vec![l.launcher.clone(), "-".into()]
            });
            return wt::wt_argv_cmd(&s.wt_exe, name, &l.window_dir, &cmd, s.profile.as_deref(), self.scheme, spot);
        }
        let Some(l) = s.wsl_for(env) else {
            let spec = deck_core::wt_spec::launch_spec_for(name, &state, argv, account);
            return wt::wt_argv(&s.wt_exe, name, folder, &s.shell, &s.script.to_string_lossy(), &spec, s.profile.as_deref(), self.scheme, spot);
        };
        // Ein Ordner außerhalb der Distro (anderes Laufwerk ohne Einhängung) bleibt ohne
        // Linux-Pfad: dann startet der Agent in seinem Home.
        let cwd = l.wsl.to_linux(folder).unwrap_or_else(|| if l.wsl.home.is_empty() { "~".into() } else { l.wsl.home.clone() });
        let spec = deck_core::wsl_launch::WslSpec {
            slot: name.to_string(),
            state: state.into_owned(),
            distro: l.wsl.distro.clone(),
            mount: l.wsl.mount_root.clone(),
            cwd,
            script: l.script.clone(),
            args: argv.to_vec(),
        };
        let cmd = vec![l.launcher.clone(), wt::encode_spec(&spec.to_json())];
        wt::wt_argv_cmd(&s.wt_exe, name, &l.window_dir, &cmd, s.profile.as_deref(), self.scheme, spot)
    }
}
