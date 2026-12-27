//! Der Remote-Modus: ist er an, startet jeder neue Agent auf dem eingerichteten Server
//! (`deck_core::remote`). Läuft ein Agent schon, bleibt er, wo er ist, bis der Nutzer ihn umzieht
//! (`to_server.rs`). Die Verbindung
//! hält `deck_services::remote::hub::Hub`; hier steht, was das Deck damit tut.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use deck_core::agent_flags::flags;
use deck_core::claude::settings::read_values;
use deck_core::i18n::Lang;
use deck_core::remote::host::Host;
use deck_core::remote::accounts::{LoginCall, LoginSpec, ServerAccount};
use deck_core::remote::launch::{BASE, encode, server_program};
use deck_core::remote::probe::{Facts, RemoteAction, RemoteCheck, checks};
use deck_core::remote::slots::server_slot;
use deck_core::remote::view::{RemoteAccount, RemoteLink, RemoteView};
use deck_core::remote::{DECK_ID, MODE, Remote, SERVERS};
use deck_core::restore::Env;
use deck_core::start_folders::same_folder;
use deck_core::view::DeckView;
use deck_core::wsl::AgentEnv;
use deck_services::remote::hub::{Hub, HubPaths, LinkState, Status};
use deck_services::remote::ssh::{Problem, RealSsh, Ssh};
use serde_json::Value;

use crate::applog::note;
use crate::deck::Deck;
use crate::wt_setup::RemoteLaunch;

/// So lange läuft ein Agent weiter, dessen Fenster zuging: schließt Windows beim
/// Herunterfahren die Fenster, kommt die Meldung dazu oft erst danach.
const END_AFTER_S: f64 = 60.0;
const NOT_SET: &str = "REMOTE_NOT_CONFIGURED";

#[derive(Default)]
pub struct RemoteDeck {
    /// `None` in Tests ohne Server.
    pub hub: Option<Hub>,
    pub env: Option<AgentEnv>,
    pub windows: crate::remote_picture::ServerSlots,
    /// Zuletzt geprüfter, noch nicht eingerichteter Server.
    draft: String,
    checks: Vec<RemoteCheck>,
    pub(crate) to_server: crate::to_server::ToServer,
    pub(crate) crew: crate::crew::Crew,
    /// Sitzungen ohne Fenster: Name, wann sie enden.
    ending: Vec<(String, f64)>,
}

fn new_deck_id() -> String {
    // Aus Uhr und Prozess: muss nur zwei Rechner desselben Nutzers unterscheiden.
    let t = (crate::now() * 1000.0) as u64 ^ (u64::from(std::process::id()) << 20);
    format!("d{:07x}", t & 0xfff_ffff)
}

fn access_check(problem: Problem, lang: Lang) -> RemoteCheck {
    let (text, action) = match problem {
        Problem::Access => (lang.l("Der Server lässt dich noch nicht hinein", "The server does not let you in yet"), Some(RemoteAction::Access)),
        Problem::Unreachable => (lang.l("Der Server ist nicht erreichbar. Stimmt die Adresse, ist das VPN an?", "The server cannot be reached. Is the address right, is the VPN on?"), None),
        Problem::Broken => (lang.l("Der Server antwortet nicht wie erwartet", "The server does not answer as expected"), None),
    };
    RemoteCheck { ok: false, required: true, text: text.to_string(), command: None, action }
}

impl Deck {
    /// Beim Start: die echte Verbindung aufbauen, wenn ein Server eingerichtet ist.
    pub fn start_remote(&mut self) {
        self.use_server(Arc::new(RealSsh)).start();
    }

    /// Wie [`Deck::start_remote`], ohne den Thread der Verbindung (Tests).
    pub(crate) fn use_server(&mut self, ssh: Arc<dyn Ssh>) -> Hub {
        let paths = HubPaths {
            state_dir: self.paths.state_dir.clone(),
            linux_dir: self.paths.exe_dir.join("linux"),
            claude_dir: deck_core::paths::claude_dir(),
            app_dir: self.paths.app_dir.clone(),
            // Neben dem App-Ordner, wie `usage::shared::default_dir`; so lesen Tests nie den echten.
            usage_dir: self.paths.app_dir.with_file_name("claude-usage"),
        };
        let hub = Hub::new(ssh, paths, Arc::new(|m| note(format!("Server: {m}"))));
        self.services.set_server(&hub);
        self.remote.hub = Some(hub.clone());
        self.apply_remote();
        hub
    }

    /// Einstellungen übernehmen, beim Start und nach jeder Änderung.
    pub fn apply_remote(&mut self) {
        let Some(hub) = self.remote.hub.clone() else { return };
        let remote = Remote::from_settings(&self.store.settings, &self.paths.app_dir.to_string_lossy());
        if remote.is_some() && self.setting_str(DECK_ID).is_none() {
            self.put(DECK_ID, new_deck_id().into());
        }
        if let Some(r) = &remote {
            let _ = std::fs::create_dir_all(r.to_windows(&r.repos_root));
        }
        self.tell_server_accounts();
        hub.configure(remote.clone(), &self.setting_str(DECK_ID).unwrap_or_default());
        self.wt.set_remote(remote.clone().map(|remote| RemoteLaunch {
            remote,
            hub,
            launcher: self.paths.remote_launcher().to_string_lossy().into_owned(),
            window_dir: deck_core::paths::home_dir().to_string_lossy().into_owned(),
            claude_settings: self.paths.claude_settings.clone(),
        }));
        let env = remote.map(AgentEnv::Remote);
        if env != self.remote.env {
            self.services.set_mirror(&self.paths.state_dir, env.as_ref().and_then(crate::second_env::projects_of));
            self.remote.env = env;
        }
        self.refresh_sync();
        self.refresh_guests();
    }

    fn remote_wanted(&self) -> bool {
        self.store.settings.get(MODE).and_then(Value::as_bool).unwrap_or(false)
    }

    /// Starten neue Agenten auf dem Server?
    pub fn remote_mode(&self) -> bool {
        self.remote.env.is_some() && self.remote_wanted()
    }

    fn link(&self) -> LinkState {
        self.remote.hub.as_ref().map(|h| h.status().link).unwrap_or_default()
    }

    /// Eingeschaltet, aber gerade nicht zu erreichen: dann fragt das Deck, statt still auf dem
    /// Laptop zu starten.
    pub fn remote_offline(&self) -> bool {
        self.remote_mode() && matches!(self.link(), LinkState::Down(_))
    }

    /// Der Ordner auf dem Server (im Spiegel) zu einem Block: das gleichnamige Repo, sonst
    /// der Repos-Ordner dort.
    pub fn remote_folder(&self, win: &str) -> Option<String> {
        let r = self.remote.env.as_ref()?.remote()?;
        let root = r.to_windows(&r.repos_root);
        let here = self.wt.folder(win).filter(|f| !self.repos_root.as_ref().is_some_and(|p| same_folder(&p.to_string_lossy(), f)));
        let name = here.as_deref().and_then(|f| Path::new(f).file_name());
        let repo = name.map(|n| Path::new(&root).join(n)).filter(|p| p.join(".git").is_dir());
        Some(repo.map_or(root, |p| p.to_string_lossy().into_owned()))
    }

    /// ＋ im Remote-Modus: ein Agent auf dem Server, mit Modell und Effort wie sonst.
    pub fn create_remote(&mut self, win: &str, now: f64) {
        let Some(folder) = self.remote_folder(win).filter(|_| self.wt.has(win)) else { return };
        let args = flags(None, self.chosen_model().as_deref(), self.chosen_effort(), None);
        let (_, account, entry) = self.account_for_new(Env::Remote, now);
        if let Some(slot) = self.wt.resume_agent(Env::Remote, win, "", Some(&folder), &args, None, account.as_ref()) {
            self.forget_account_traces(&slot);
            self.started(&slot, &folder, win, entry, now);
        }
    }

    /// Der Agent ist im Deck geschlossen: auch dort beenden.
    pub(crate) fn end_remote(&mut self, slot: &str) {
        if self.wt.env_of(slot) == Env::Remote
            && let Some(h) = &self.remote.hub
        {
            h.close(slot);
        }
    }

    /// Sein Fenster ging zu, ohne das Deck: nach einer Frist beenden, außer er bekommt bis
    /// dahin wieder eins.
    pub(crate) fn end_remote_later(&mut self, slot: &str, steady: f64) {
        if self.wt.env_of(slot) == Env::Remote
            && let Some(name) = self.remote.hub.as_ref().and_then(|h| h.detach(slot))
        {
            self.remote.ending.push((name, steady + END_AFTER_S));
        }
    }

    /// Für den Tastatur-Haken (`remote_picture.rs`), jeden Takt.
    pub(crate) fn note_server_windows(&self) {
        let now: std::collections::BTreeSet<String> = self.shown_slots.iter().filter(|s| self.wt.env_of(s) == Env::Remote).cloned().collect();
        if let Ok(mut w) = self.remote.windows.write()
            && *w != now
        {
            *w = now;
        }
    }

    pub(crate) fn drive_remote_ends(&mut self, steady: f64) {
        if self.remote.ending.is_empty() || self.session_ending() {
            return;
        }
        let Some(h) = self.remote.hub.clone() else { return };
        self.remote.ending.retain(|(name, at)| {
            let due = steady >= *at;
            if due {
                h.end(name);
            }
            !due
        });
    }

    /// Für „Ticket zuweisen“: Zustandsordner und Slot, wie der Agent auf dem Server sie
    /// kennt, und der Ordner über den Repos, wenn er nicht schon in einem steht.
    pub(crate) fn remote_ticket_places(&self, slot: &str) -> Option<(PathBuf, String, Option<String>)> {
        let r = self.env_of_slot(slot).remote()?;
        let name = self.remote.hub.as_ref()?.slots().name_of(slot)?.to_string();
        let state = format!("{}/{BASE}/sessions/{name}/state", r.home);
        let in_repo = self.restore.started_in.get(slot).is_some_and(|f| Path::new(f).join(".git").exists());
        Some((PathBuf::from(state), server_slot(&name).to_string(), (!in_repo).then(|| r.repos_root.clone())))
    }

    /// Kacheln auf dem Server sagen, wenn ihr Stand nicht mehr stimmt oder Claude dort eine
    /// neue Anmeldung braucht. Der Repos-Ordner dort ist kein fremder Ordner.
    pub(crate) fn mark_remote(&self, view: &mut DeckView) {
        let (Some(h), Some(r)) = (&self.remote.hub, self.remote.env.as_ref().and_then(AgentEnv::remote)) else { return };
        let s = h.status();
        let accounts = self.account_list();
        let label = |slot: &str| match s.link {
            LinkState::Down(_) => Some(self.lang.l("Server getrennt", "Server offline")),
            // Zieht er gerade um, sagt die Kachel das.
            _ if self.acc.moves.iter().any(|m| m.slot == slot) => None,
            _ => s.login(&self.running_account(slot, &accounts)).filter(|l| l.needs_login()).map(|_| self.lang.l("Claude-Anmeldung nötig", "Claude sign-in needed")),
        };
        let root = r.to_windows(&r.repos_root);
        for t in view.blocks.iter_mut().flat_map(|b| b.tiles.iter_mut()).filter(|t| self.wt.env_of(&t.slot) == Env::Remote) {
            if let Some(l) = label(&t.slot) {
                t.status_label = l.to_string();
            }
            if self.restore.started_in.get(&t.slot).is_some_and(|f| same_folder(f, &root)) {
                t.folder = None;
            }
        }
    }

    // ── Einstellungsfenster ──────────────────────────────────────────────────────

    pub fn remote_view(&self) -> RemoteView {
        let r = self.remote.env.as_ref().and_then(AgentEnv::remote);
        let status = self.remote.hub.as_ref().map(Hub::status).unwrap_or_default();
        RemoteView {
            host: if self.remote.draft.is_empty() { r.map(|r| r.host.to_string()).unwrap_or_default() } else { self.remote.draft.clone() },
            configured: r.is_some(),
            mode: self.remote_mode(),
            link: match status.link {
                LinkState::Off => RemoteLink::Off,
                LinkState::Connecting => RemoteLink::Connecting,
                LinkState::Up => RemoteLink::Up,
                LinkState::Down(Problem::Unreachable) => RemoteLink::Unreachable,
                LinkState::Down(Problem::Access) => RemoteLink::Denied,
                LinkState::Down(Problem::Broken) => RemoteLink::Broken,
            },
            checks: self.remote.checks.clone(),
            repos_root: r.map(|r| r.repos_root.clone()).unwrap_or_default(),
            accounts: self.remote_accounts(&status),
            sessions: self.remote_sessions(),
            sync_problem: self.remote.hub.as_ref().filter(|_| r.is_some()).and_then(Hub::sync_problem),
            guests: self.guests(),
        }
    }

    fn remote_accounts(&self, status: &Status) -> Vec<RemoteAccount> {
        let Some(h) = self.remote.hub.as_ref().filter(|_| self.remote.env.is_some()) else { return Vec::new() };
        let of = |a: ServerAccount| {
            let l = status.logins.iter().find(|l| l.id == a.id);
            RemoteAccount { state: l.map(|l| l.state), until: l.and_then(|l| l.until), id: a.id, label: a.label }
        };
        h.accounts().into_iter().map(of).collect()
    }

    fn remote_sessions(&self) -> u32 {
        self.remote.hub.as_ref().map_or(0, |h| h.slots().sessions.len() as u32)
    }

    /// Ein anderer Server oder keiner: nur ohne offene Agenten dort. Sitzungen ohne Fenster
    /// zählen nicht, sonst ließe sich ein Server nie entfernen, der nicht mehr antwortet.
    fn may_leave_server(&self) -> Result<(), String> {
        let open = self.remote.hub.as_ref().map_or(0, |h| h.slots().sessions.values().filter(|e| e.slot.is_some()).count());
        match open {
            0 => Ok(()),
            n if self.lang.is_english() => Err(format!("Close the agents on the server first ({n} open)")),
            n => Err(format!("Erst die Agenten auf dem Server schließen ({n} offen)")),
        }
    }

    /// Vor dem Entfernen: was dort noch ohne Fenster läuft, beenden. `true` = der Server hat
    /// noch nicht alles bestätigt und ist zu erreichen.
    pub fn leave_server(&self) -> Result<bool, String> {
        self.may_leave_server()?;
        let Some(h) = &self.remote.hub else { return Ok(false) };
        for name in h.slots().sessions.into_keys() {
            h.end(&name);
        }
        Ok(self.remote_sessions() > 0 && self.link() == LinkState::Up)
    }

    pub fn begin_remote_check(&mut self, text: &str) -> Result<Host, String> {
        let host = Host::parse(text).map_err(|_| self.lang.l("Diese Adresse ist nicht lesbar. Beispiel: name@server", "This address is not readable. Example: name@server").to_string())?;
        let same = self.remote.env.as_ref().and_then(AgentEnv::remote).is_some_and(|r| r.host == host);
        if !same && self.remote.env.is_some() {
            self.may_leave_server()?;
        }
        Ok(host)
    }

    /// Ergebnis einer Prüfung. Ist alles da, gilt der Server als eingerichtet.
    pub fn finish_remote_check(&mut self, host: &Host, found: Result<Facts, (Problem, String)>) {
        self.remote.draft = host.to_string();
        let facts = match found {
            Ok(f) => f,
            Err((p, why)) => {
                note(format!("Server prüfen: {}: {why}", p.code()));
                self.remote.checks = vec![access_check(p, self.lang)];
                return;
            }
        };
        self.remote.checks = checks(&facts, self.lang);
        if deck_core::remote::probe::ready(&self.remote.checks) {
            let known = self.remote.env.as_ref().and_then(AgentEnv::remote).filter(|r| r.host == *host).map(|r| r.repos_root.clone());
            let root = known.unwrap_or_else(|| if facts.repos.is_empty() { facts.home.clone() } else { facts.repos.clone() });
            self.put(SERVERS, Value::Array(vec![Remote::to_entry(host, &facts.home, &root, facts.remote_control)]));
            self.remote.draft.clear();
            self.apply_remote();
        }
        if let Some(h) = &self.remote.hub {
            h.check_login();
            h.retry_now();
        }
    }

    pub fn set_remote_mode(&mut self, on: bool) -> Result<(), String> {
        if on && self.remote.env.is_none() {
            return Err(NOT_SET.into());
        }
        self.put(MODE, on.into());
        note(format!("Remote-Modus {}", if on { "an: neue Agenten starten auf dem Server" } else { "aus" }));
        self.apply_remote();
        Ok(())
    }

    /// `path` = geprüfter Linux-Ordner.
    pub fn set_remote_repos(&mut self, path: &str) -> Result<(), String> {
        let r = self.remote.env.as_ref().and_then(AgentEnv::remote).cloned().ok_or(NOT_SET)?;
        self.put(SERVERS, Value::Array(vec![Remote::to_entry(&r.host, &r.home, path, r.remote_control)]));
        self.apply_remote();
        Ok(())
    }

    pub fn remove_remote(&mut self) -> Result<(), String> {
        self.may_leave_server()?;
        self.store.settings.remove(SERVERS);
        self.store.settings.remove(MODE);
        self.store.save_settings();
        (self.remote.checks, self.remote.draft) = (Vec::new(), String::new());
        self.apply_remote();
        Ok(())
    }

    /// Kommandozeile für einen Schritt der Einrichtung im eigenen Fenster (`deck-remote`).
    pub fn remote_step_line(&mut self, action: RemoteAction, host: &Host, done: &Path) -> Vec<String> {
        let step = match action {
            RemoteAction::Access => "key",
            RemoteAction::InstallClaude => "install",
            RemoteAction::Login => "login",
        };
        let english = Lang::normalize(read_values(&self.paths.claude_settings).language.as_ref()).is_english();
        let title = self.lang.l("Agent Deck Server", "Agent Deck server");
        self.wt.front_once(title.to_string());
        let mut line: Vec<String> = [self.wt.wt_exe(), "-w", "new", "new-tab", "--title", title, "--suppressApplicationTitle"].map(String::from).into();
        line.extend([self.paths.remote_launcher().to_string_lossy().into_owned(), step.into(), host.to_string(), done.to_string_lossy().into_owned()]);
        if action == RemoteAction::Login
            && let Some(h) = &self.remote.hub
            && let Ok(stamp) = h.stamp()
        {
            // Ohne E-Mail, wie jede Startangabe: der Server kennt sie aus der Kontenliste.
            let accounts = h.accounts().into_iter().map(|a| ServerAccount { mail: None, ..a }).collect();
            let login = LoginSpec { deck: self.setting_str(DECK_ID).unwrap_or_default(), accounts, english, run: format!("l{:x}", (crate::now() * 1000.0) as u64) };
            line.push(format!("--spec={}", encode(&LoginCall { program: server_program(&stamp), login })));
        }
        if english {
            line.push("--english".into());
        }
        line
    }
}
