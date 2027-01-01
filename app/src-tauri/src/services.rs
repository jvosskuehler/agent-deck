//! Die Hintergrunddienste aus `crates/deck-services`, so verdrahtet, wie das Deck sie
//! braucht: Usage, KI-Zusammenfassung samt Ticket/PR-Erkennung, git-Branches der
//! Agenten-Ordner (gecacht), Beenden der Prozesse geschlossener Chats. Usage gibt es je Konto: das
//! Hauptkonto wie bisher, jedes weitere angemeldete mit eigenem Poller
//! (`deck_services::usage::per_account`).
//!
//! Jeder Dienst ist optional: Tests bauen [`Services::inert`] ohne einen davon (nichts
//! läuft an, nichts geht nach außen), die App [`Services::system`] mit allen.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use deck_core::claude::refs::Refs;
use deck_core::config::{HOVER_SUMMARY, HOVER_SUMMARY_PREFETCH, TICKET_AUTODETECT};
use deck_core::git_head::{BranchCache, GitFs, NoGit};
use deck_core::i18n::Lang;
use deck_core::restore::Env;
use deck_core::view::UsageView;
use deck_core::wsl::AgentEnv;
use deck_services::orphans::{OrphanWatch, Win32Source};
use deck_core::worktree_cleanup::Place;
use deck_services::remote::hub::Hub;
use deck_services::worktree_cleanup::{RealGit, WorktreeCleanup};
use deck_services::summary::{ChatInfo, InfoCallback, SummaryService};
use deck_services::updater::{PowerShellLauncher, Updater, UreqReleases};
use deck_services::usage::UsageService;

use crate::app_paths::Paths;
use crate::second_env::projects_of;

/// So oft (s) wird nach Chat-Infos offener Agenten geschaut (Python `PREFETCH_EVERY_S`).
const PREFETCH_EVERY_S: f64 = 5.0;
/// Alte Zusammenfassungen so lange behalten (Tage, Python `summarize.prune`).
const SUMMARY_KEEP_DAYS: f64 = 14.0;

/// Weckt den Takt, wenn ein Dienst etwas Neues hat.
pub type Wake = Arc<dyn Fn() + Send + Sync>;

pub struct Services {
    usage: Option<UsageService>,
    /// Poller der weiteren Konten, je Id ([`Services::sync_account_usage`]).
    account_usage: BTreeMap<String, UsageService>,
    /// Stände für Tests, die ohne Dienste Limits durchspielen.
    #[cfg(test)]
    pub test_usage: HashMap<String, deck_core::claude::usage::UsageSnapshot>,
    #[cfg(test)]
    pub remembered: Mutex<Vec<(String, Place)>>,
    summary: Option<Arc<SummaryService>>,
    /// Dasselbe für Sessions der zweiten Umgebung ([`Services::set_other_sessions`]).
    other_summary: Option<Arc<SummaryService>>,
    /// Dasselbe für Agenten auf einem Server: ihre Transcripts liegen im Spiegel.
    remote_summary: Option<Arc<SummaryService>>,
    other_sessions: HashMap<String, Env>,
    refs: Arc<Mutex<HashMap<String, Refs>>>,
    /// Zuletzt gemeldete Zusammenfassung je Session: dieselbe noch einmal weckt den Takt nicht.
    told_summaries: Arc<Mutex<HashMap<String, Option<String>>>>,
    wake: Wake,
    /// Zusammenfassungen vorab erzeugen (kostet `claude`-Läufe).
    prefetch_summaries: bool,
    last_prefetch: f64,
    /// Liest `.git/HEAD` (Tests: nie).
    git: Box<dyn GitFs>,
    /// Gelesene Branches je Ordner, höchstens alle paar Sekunden neu.
    branch_cache: BranchCache,
    /// Ticket-worktrees freier Slots, bis sie gemergt sind (`crate::worktree_cleanup`).
    worktrees: Option<Arc<WorktreeCleanup>>,
    server: Arc<OnceLock<Hub>>,
    updater: Option<Arc<Updater>>,
}

impl Services {
    /// Ohne jeden Dienst (Tests).
    pub fn inert() -> Services {
        Services {
            usage: None,
            account_usage: BTreeMap::new(),
            #[cfg(test)]
            test_usage: HashMap::new(),
            #[cfg(test)]
            remembered: Default::default(),
            summary: None,
            other_summary: None,
            remote_summary: None,
            other_sessions: Default::default(),
            refs: Arc::default(),
            told_summaries: Arc::default(),
            wake: Arc::new(|| {}),
            prefetch_summaries: false,
            last_prefetch: f64::NEG_INFINITY,
            git: Box::new(NoGit),
            branch_cache: BranchCache::default(),
            worktrees: None,
            server: Default::default(),
            updater: None,
        }
    }

    /// Alle Dienste, echt.
    /// Bei Agenten in WSL (`env`): Zusammenfassung mit dem `claude` der Distro, Usage mit
    /// deren Anmeldung. `other` = die zweite Umgebung: ihre Sessions fasst ihr eigenes
    /// `claude` zusammen, Usage bleibt die der eingestellten.
    pub fn system(paths: &Paths, lang: Lang, wake: Wake, env: &AgentEnv, other: Option<&AgentEnv>) -> Services {
        let wsl = env.wsl();
        let summarizer = |env: &AgentEnv| {
            let s = Arc::new(match env.wsl() {
                // Ohne Home der Distro kein Ordner: dann findet der Dienst nichts, bleibt aber in WSL.
                Some(w) => SummaryService::system_wsl(&paths.state_dir, projects_of(env).unwrap_or_else(|| paths.projects_dir.clone()), &w.distro),
                None => SummaryService::system(&paths.state_dir),
            });
            s.set_log(Arc::new(crate::applog::note));
            s
        };
        let summary = summarizer(env);
        summary.prune(SUMMARY_KEEP_DAYS);
        let other_summary = other.map(summarizer);
        if [Some(env), other].into_iter().flatten().any(|e| e.wsl().is_none()) {
            let titles = deck_services::resume_title::ResumeTitles::new(
                deck_core::claude::summary_cache::summary_dir(&paths.state_dir),
                deck_core::claude::summary_cache::projects_dir(),
                deck_core::paths::claude_dir().join("sessions"),
            );
            deck_services::resume_title::start(titles, Arc::new(crate::applog::note));
        }
        let wsl_login = wsl.and_then(|w| {
            Some(deck_services::usage::WslLogin {
                distro: w.distro.clone(),
                credentials: PathBuf::from(w.claude_dir()?).join(".credentials.json"),
                claude_json: PathBuf::from(w.claude_json()?),
            })
        });
        let usage = UsageService::system_in(lang, wsl_login);
        let w = wake.clone();
        usage.start(Box::new(move |_| w()));
        let orphans = Arc::new(OrphanWatch::new(Arc::new(Win32Source), &paths.app_dir, &paths.state_dir));
        crate::orphans::start(orphans);
        let server = Arc::new(OnceLock::new());
        let git = RealGit { wsl: Arc::new(deck_services::wsl_cli::WslExe), server: server.clone() };
        let worktrees = Arc::new(WorktreeCleanup::new(Arc::new(git), &paths.app_dir));
        crate::worktree_cleanup::start(worktrees.clone());
        Services {
            usage: Some(usage),
            account_usage: BTreeMap::new(),
            #[cfg(test)]
            test_usage: HashMap::new(),
            #[cfg(test)]
            remembered: Default::default(),
            summary: Some(summary),
            other_summary,
            remote_summary: None,
            other_sessions: Default::default(),
            refs: Arc::default(),
            told_summaries: Arc::default(),
            wake,
            prefetch_summaries: HOVER_SUMMARY && HOVER_SUMMARY_PREFETCH,
            last_prefetch: f64::NEG_INFINITY,
            git: Box::new(deck_services::git_fs::StdGitFs),
            branch_cache: BranchCache::default(),
            worktrees: Some(worktrees),
            server,
            updater: None,
        }
    }

    /// Selbst-Update starten, aber nur für das installierte Deck (nicht aus `target\`)
    /// und nur, wenn keine Erweiterung es verbietet.
    pub fn start_updater(&mut self, paths: &Paths, allowed: bool) {
        let installed = paths.exe_dir.eq(&paths.app_dir.join("bin"));
        if !allowed || !installed {
            crate::applog::note(format!("Selbst-Update: aus ({})", if allowed { "nicht aus dem Installationsordner gestartet" } else { "von einer Erweiterung abgeschaltet" }));
            return;
        }
        let updater = Arc::new(Updater::new(Arc::new(UreqReleases::new()), Arc::new(PowerShellLauncher), env!("CARGO_PKG_VERSION"), &paths.app_dir));
        crate::updater::start(updater.clone());
        self.updater = Some(updater);
    }

    /// Vom Takt: Selbst-Update an? Arbeitet ein Agent (dann wartet die Installation)?
    pub fn set_update_gate(&self, enabled: bool, busy: bool) {
        if let Some(u) = &self.updater {
            u.set_gate(enabled, busy);
        }
    }

    /// Ab sofort mit diesem Projektkürzel im Chat suchen (`Deck::ticket_prefix`; leer =
    /// allgemein).
    pub fn set_ticket_prefix(&self, prefix: &str) {
        for s in self.summary.iter().chain(&self.other_summary).chain(&self.remote_summary) {
            s.set_project_key(Some(prefix));
        }
    }

    /// Der Spiegel eines Servers (`None` = keiner). Ohne Dienste (Tests) geschieht nichts.
    pub fn set_mirror(&mut self, state_dir: &std::path::Path, projects: Option<PathBuf>) {
        self.remote_summary = projects.filter(|_| self.summary.is_some()).map(|p| {
            let s = SummaryService::system_mirror(state_dir, p);
            s.set_log(Arc::new(crate::applog::note));
            Arc::new(s)
        });
    }

    /// Vom Takt: Sessions, die nicht in der eingestellten Umgebung laufen.
    pub fn set_other_sessions(&mut self, sessions: HashMap<String, Env>) {
        self.other_sessions = sessions;
    }

    /// Der Dienst, der das Transcript dieser Session lesen kann.
    fn summary_for(&self, session_id: &str) -> Option<&Arc<SummaryService>> {
        let elsewhere = match self.other_sessions.get(session_id) {
            Some(Env::Remote) => self.remote_summary.as_ref(),
            Some(_) => self.other_summary.as_ref(),
            None => None,
        };
        elsewhere.or(self.summary.as_ref())
    }

    /// Unter welchem Konto das Lagebild `claude` fragt (`None` = Hauptkonto).
    pub fn set_summary_account(&self, dir: Option<std::path::PathBuf>) {
        if let Some(s) = &self.summary {
            s.set_account_dir(dir);
        }
    }

    // ── Branches ─────────────────────────────────────────────────────────────────

    /// git-Branch je Ordner der angezeigten Agenten. Läuft im 400-ms-Takt; gelesen wird
    /// ein Ordner aber höchstens alle `git_head::BRANCH_TTL_S` Sekunden, sonst kommt der
    /// Wert aus dem Cache. Ordner, nach denen keiner mehr fragt, fallen heraus.
    pub fn branches(&mut self, dirs: &[String], now: f64) -> HashMap<String, String> {
        self.branch_cache.retain(dirs);
        let mut out = HashMap::new();
        for d in dirs {
            if let Some(b) = self.branch_cache.get(d, now, self.git.as_ref()) {
                out.insert(d.clone(), b);
            }
        }
        out
    }

    pub fn set_lang(&mut self, lang: Lang) {
        for u in self.usage.iter().chain(self.account_usage.values()) {
            u.set_lang(lang);
        }
    }

    // ── worktrees freier Slots ─────────────────────────────────────────────

    /// Über diese Verbindung laufen die git-Aufrufe auf dem Server.
    pub fn set_server(&self, hub: &Hub) {
        let _ = self.server.set(hub.clone());
    }

    /// Ein Slot gibt seinen Ticket-worktree frei.
    pub fn remember_worktree(&self, path: &str, place: &Place, now: f64) {
        #[cfg(test)]
        self.remembered.lock().unwrap().push((path.into(), place.clone()));
        if let Some(w) = &self.worktrees {
            w.remember(path, place, now);
        }
    }

    /// Ordner der lebenden Agenten: dort wird nichts abgeräumt.
    pub fn set_live_dirs(&self, dirs: Vec<String>) {
        if let Some(w) = &self.worktrees {
            w.set_live(dirs);
        }
    }

    // ── Usage ────────────────────────────────────────────────────────────────────

    pub fn usage_view(&self, lang: Lang) -> Option<UsageView> {
        self.usage.as_ref().map(|u| u.view(lang))
    }

    /// Der rohe Stand (Prozente, Resets) für die Hochrechnung der Info-Karte.
    pub fn usage_snapshot(&self) -> Option<deck_core::claude::usage::UsageSnapshot> {
        self.usage.as_ref().map(|u| u.snapshot())
    }

    /// Der Stand eines Kontos (`main` = Hauptkonto); `None` = kein Poller dafür.
    pub fn account_snapshot(&self, id: &str) -> Option<deck_core::claude::usage::UsageSnapshot> {
        #[cfg(test)]
        if let Some(s) = self.test_usage.get(id) {
            return Some(s.clone());
        }
        let service = if id == deck_core::accounts::MAIN { self.usage.as_ref() } else { self.account_usage.get(id) };
        service.map(UsageService::snapshot)
    }

    /// Die Poller der weiteren Konten an den Bestand anpassen: `want` sind die
    /// angemeldeten mit ihrem Konfigurationsordner. Neue starten, die übrigen enden. Ohne
    /// Usage-Dienst (Tests) geschieht nichts.
    pub fn sync_account_usage(&mut self, lang: Lang, want: &[(String, PathBuf)]) {
        if self.usage.is_none() {
            return;
        }
        self.account_usage.retain(|id, _| want.iter().any(|(w, _)| w == id));
        for (id, dir) in want {
            if !self.account_usage.contains_key(id) {
                use deck_services::account_dirs::{CLAUDE_JSON, CREDENTIALS};
                let service = deck_services::usage::per_account::system(lang, id, dir.join(CREDENTIALS), dir.join(CLAUDE_JSON));
                let wake = self.wake.clone();
                service.start(Box::new(move |_| wake()));
                self.account_usage.insert(id.clone(), service);
            }
        }
    }

    /// Ein Konto ist entfernt: Poller beenden, seinen Cache löschen.
    pub fn drop_account_usage(&mut self, id: &str) {
        if self.usage.is_none() {
            return;
        }
        self.account_usage.remove(id);
        deck_services::usage::per_account::forget(id);
    }

    // ── Zusammenfassung und Bezüge ───────────────────────────────────────────────

    pub fn summary(&self, session_id: &str) -> Option<String> {
        let s = self.summary.as_ref()?;
        (!session_id.is_empty()).then(|| s.cached_summary(session_id)).flatten()
    }

    /// Bezüge und (mit `summarize`) die Zusammenfassung im Hintergrund sicherstellen.
    /// Was sich dabei ändert, weckt den Takt (Karte und Tooltip ziehen nach).
    pub fn request_info(&self, session_id: &str, cwd: &str, lang: Lang, summarize: bool) {
        let Some(s) = self.summary_for(session_id) else { return };
        if !(TICKET_AUTODETECT || summarize) {
            return;
        }
        let (refs, told, wake) = (self.refs.clone(), self.told_summaries.clone(), self.wake.clone());
        let cb: InfoCallback = Arc::new(move |sid: &str, info: ChatInfo| {
            let news = match info {
                ChatInfo::Refs(r) => refs.lock().is_ok_and(|mut m| m.insert(sid.to_string(), r.clone()) != Some(r)),
                ChatInfo::Summary(s) => told.lock().is_ok_and(|mut m| m.insert(sid.to_string(), s.clone()) != Some(s)),
            };
            if news {
                wake();
            }
        });
        s.request(session_id, Some(cwd).filter(|c| !c.is_empty()), lang, summarize && HOVER_SUMMARY, cb);
    }

    /// Chat-Infos offener Agenten vorab holen, gedrosselt (alle 5 s). Das Lagebild nur
    /// für die Sessions in `settled`: solange ein Agent arbeitet, ändert sich sein Stand
    /// mit jedem Werkzeugaufruf, gefragt wird, wenn er fertig ist oder wartet.
    pub fn prefetch(&mut self, now: f64, sessions: &[(String, String)], settled: &[String], lang: Lang) {
        if now - self.last_prefetch < PREFETCH_EVERY_S {
            return;
        }
        self.last_prefetch = now;
        // Nur die offenen Sessions merken: sonst wüchsen beide Listen, solange das Deck läuft.
        let open = |sid: &String| sessions.iter().any(|(s, _)| s == sid);
        let _ = self.refs.lock().map(|mut m| m.retain(|sid, _| open(sid)));
        let _ = self.told_summaries.lock().map(|mut m| m.retain(|sid, _| open(sid)));
        for (sid, cwd) in sessions {
            self.request_info(sid, cwd, lang, self.prefetch_summaries && settled.contains(sid));
        }
    }

    /// Erkannte Bezüge: frische aus den Aufträgen, sonst aus dem Cache auf der Platte
    /// (der überlebt einen Neustart des Decks).
    pub fn detected_refs(&self, sessions: &[(String, String)]) -> HashMap<String, Refs> {
        let mut out = self.refs.lock().map(|m| m.clone()).unwrap_or_default();
        if let Some(s) = &self.summary {
            for (sid, _) in sessions {
                if !out.contains_key(sid) {
                    let r = s.cached_refs(sid);
                    if let Ok(mut m) = self.refs.lock() {
                        m.insert(sid.clone(), r.clone());
                    }
                    out.insert(sid.clone(), r);
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_services_nothing_runs_and_nothing_breaks() {
        let mut s = Services::inert();
        assert!(s.usage_view(Lang::German).is_none());
        assert_eq!(s.summary("abc"), None);
        s.prefetch(100.0, &[("abc".into(), String::new())], &["abc".into()], Lang::German);
        assert!(s.detected_refs(&[]).is_empty());
        assert!(s.branches(&["C:/Repos/agent-deck".into()], 100.0).is_empty(), "ohne Dateisystem kein Branch");
        s.set_ticket_prefix("ABC");
    }
}
