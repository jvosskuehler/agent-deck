//! Das Deck ohne Fenster: Zustand, Poll-Takt und Anzeigemodell.
//!
//! Was `deck/ui/panel.py` und `refresh.py` je Takt tun, in der Reihenfolge von dort:
//! verwaiste Bindungen abräumen, neuen Chat auto-fokussieren, „gesehen“ setzen, Zustände lesen,
//! Hook-Modi übernehmen, Startmodus antreiben, Ansicht bauen, Erweiterungen anstoßen. Die Themen stehen in
//! eigenen Dateien (`window_sync.rs`, `actions.rs`, `ticket.rs`) als `impl Deck`.
//!
//! Alles mit Wirkung nach außen geht über den Windows-Terminal-Host ([`WtHost`]), den
//! `Desktop`-Trait und [`crate::services::Services`]; Tests reichen Attrappen herein.

use std::collections::HashMap;
use std::sync::Arc;

use deck_core::appearance::Appearance;
use deck_core::auto_compact::CompactMemo;
use deck_core::bind_store::BindStore;
use deck_core::claude::refs::Refs;
use deck_core::claude::settings::{BYPASS_MODE, DefaultModeCache};
use deck_core::config::{MODE_CYCLE, WINDOWS};
use deck_core::crash_resume::{Pending, ResumeMemo};
use deck_core::deck_view::{DeckInput, StatusMemory, WindowInfo, build_deck_view, chat_worktree, slot_dirs};
use deck_core::front::BackToggle;
use deck_core::i18n::Lang;
use deck_core::api_stop::{ApiStopWatch, STOP_ERROR};
use deck_core::query_end::QueryWatch;
use deck_core::restore::Env;
use deck_core::slot_state::{SlotState, StateFolder};
use deck_core::status_model::{adopt_hook_mode, deck_mode, mode_cycle};
use deck_core::view::{DeckView, RefView};
use deck_win::effects::Desktop;

use crate::app_paths::Paths;
use crate::extension::Extensions;
use crate::refs_files::RefsFiles;
use crate::services::Services;
use crate::wt_host::WtHost;

/// Per ＋ angeforderte Agenten, deren Slot noch nicht gemeldet ist.
#[derive(Debug, Clone)]
pub struct AwaitNew {
    /// Block des zuletzt angeforderten.
    pub win: String,
    /// Noch nicht gemeldete, in Klickreihenfolge.
    pub slots: Vec<String>,
    /// Bekommt die Tastatur, sobald er da ist: der zuletzt angeklickte.
    pub target: Option<String>,
    /// Zeit des letzten Klicks.
    pub ts: f64,
}

pub struct Deck {
    pub paths: Paths,
    /// Wo die Agenten laufen (`agent_env.rs`); gilt bis zum nächsten Start.
    pub env: deck_core::wsl::AgentEnv,
    /// Die zweite Umgebung daneben, für einzelne Agenten (`second_env.rs`).
    pub other: Option<deck_core::wsl::AgentEnv>,
    /// Der Server für Agenten im Remote-Modus (`remote.rs`).
    pub remote: crate::remote::RemoteDeck,
    /// Claudes settings.json der zweiten Umgebung, wenn das Windows ist. Die einer Distro liest
    /// der Takt nicht: `\\wsl.localhost` kann unter der Sperre Sekunden dauern.
    pub other_settings: Option<std::path::PathBuf>,
    /// WSL-Distros zur Wahl im Einstellungsfenster, einmal je Lauf gefragt.
    pub wsl_distros: std::sync::OnceLock<Vec<String>>,
    pub store: BindStore,
    pub wt: WtHost,
    pub desktop: Arc<dyn Desktop>,
    pub services: Services,
    pub lang: Lang,
    /// Zuletzt angeklickte bzw. fokussierte Kachel (weißer Ring).
    pub active_slot: Option<String>,
    /// Slot → angenommener Permission-Modus (Index in der Shift+Tab-Reihenfolge).
    pub slot_mode: HashMap<String, usize>,
    /// Slot → `ts` der zuletzt übernommenen Hook-Meldung mit Modus.
    pub mode_ts: HashMap<String, f64>,
    pub await_new: Option<AwaitNew>,
    /// Buchstabe des Heimat-Blocks (Windows Terminal über allen Repos).
    pub home_win: Option<String>,
    /// Repos-Ordner, wenn er taugt (`deck_settings::usable_repos_root`); gesetzt von
    /// `ensure_home_terminal`, beim Start und bei jeder Änderung der Einstellung.
    pub repos_root: Option<std::path::PathBuf>,
    /// Ein Dialog des Decks hat den Fokus: Auto-Fokus auslassen (er klaute ihn sonst).
    pub modal: bool,
    pub states: HashMap<String, SlotState>,
    pub live: HashMap<String, SlotState>,
    pub found: HashMap<String, String>,
    pub worktrees: HashMap<String, String>,
    /// Nummer des zuletzt übernommenen Stands der Ablage (`standby::Shelf`).
    pub(crate) shelf_seq: u64,
    state_folder: StateFolder,
    /// Gemeldete Auslastung je Konto, einmal je Takt gelesen: ein Takt fragt sechsmal danach.
    live_usage: std::cell::RefCell<HashMap<String, Option<deck_core::claude::usage_live::Live>>>,
    /// Session-ID → im Chat erkannte Ticket-/PR-Bezüge (vom Hintergrund gefüllt).
    pub detected_refs: HashMap<String, Refs>,
    /// Slot → Ticket und PR, wie die zuletzt gebaute Ansicht sie zeigt (für den Tooltip).
    pub tile_refs: HashMap<String, (Option<RefView>, Option<RefView>)>,
    /// Dasselbe für die Statuszeile im Terminal (`state\<slot>.refs.json`).
    refs_files: RefsFiles,
    /// Die Slots der zuletzt gebauten Ansicht, in Anzeigereihenfolge.
    pub shown_slots: Vec<String>,
    /// Taste „alle nach vorn“: das Fenster, aus dem man kam.
    pub front_toggle: BackToggle,
    /// Automatisches `/compact`: für welchen Cache-Stand je Slot schon gesendet wurde.
    pub compact_memo: CompactMemo,
    /// Abgestürzte Agenten, die gerade fortgesetzt werden (`crash_resume.rs`).
    pub resumes: Vec<Pending>,
    /// Wann welche Session zuletzt fortgesetzt wurde (gegen Kreisläufe).
    pub resume_memo: ResumeMemo,
    /// Monotone Uhr für die Fristen der Warteschlangen (`deck_core::steady`); `None` in
    /// Tests, die die Zeit vorgeben.
    pub mono: Option<fn() -> f64>,
    steady: deck_core::steady::Steady,
    /// Chats nach einem Neustart des Rechners wiederherstellen (`restore.rs`).
    pub restore: crate::restore::Restore,
    /// Erweiterungen dieser Ausgabe (`extension.rs`); in der Team-Ausgabe keine.
    pub ext: Extensions,
    /// Letzte Reserve-Pflege (`reserve_agent.rs`).
    pub reserve_ts: f64,
    /// Mehrere Claude-Konten: Anmeldestand, laufende Umzüge (`accounts.rs`).
    pub acc: crate::accounts::AccountsState,
    last_cycle: Option<Vec<String>>,
    memory: StatusMemory,
    /// Arbeiter und Subagents hinter ruhenden Kacheln (`quiet_tiles.rs`).
    pub(crate) quiet: crate::quiet_tiles::QuietTiles,
    /// Rückfragen, die ohne Hook endeten (abgelehnt, abgebrochen), aus dem Transcript.
    queries: QueryWatch,
    /// Antworten, die ohne Hook an der API scheiterten (Limit), aus dem Transcript.
    stops: ApiStopWatch,
    mode_cache: DefaultModeCache,
}

/// So lange nach der letzten Meldung eines Agenten bleibt sein worktree in jedem Fall stehen.
const LEFT_ALONE_S: f64 = 3600.0;

impl Deck {
    pub fn new(paths: Paths, mut wt: WtHost, desktop: Arc<dyn Desktop>, services: Services) -> Deck {
        let store = BindStore::load(&paths.app_dir);
        wt.set_color_scheme(Appearance::from_settings(&store.settings).wt_scheme());
        let lang = Lang::from_settings(&paths.claude_settings);
        let refs_files = RefsFiles::new(paths.state_dir.clone());
        let quiet = crate::quiet_tiles::QuietTiles::new(&paths.app_dir);
        Deck {
            env: deck_core::wsl::AgentEnv::from_settings(&store.settings),
            other: None,
            remote: crate::remote::RemoteDeck::default(),
            other_settings: None,
            wsl_distros: std::sync::OnceLock::new(),
            paths,
            store,
            wt,
            desktop,
            services,
            lang,
            active_slot: None,
            slot_mode: HashMap::new(),
            mode_ts: HashMap::new(),
            await_new: None,
            home_win: None,
            repos_root: None,
            modal: false,
            states: HashMap::new(),
            live: HashMap::new(),
            found: HashMap::new(),
            worktrees: HashMap::new(),
            shelf_seq: 0,
            state_folder: StateFolder::default(),
            live_usage: Default::default(),
            detected_refs: HashMap::new(),
            tile_refs: HashMap::new(),
            refs_files,
            shown_slots: Vec::new(),
            front_toggle: BackToggle::default(),
            compact_memo: CompactMemo::default(),
            resumes: Vec::new(),
            resume_memo: ResumeMemo::default(),
            mono: None,
            steady: deck_core::steady::Steady::default(),
            restore: crate::restore::Restore::default(),
            ext: Extensions::default(),
            reserve_ts: f64::NEG_INFINITY,
            acc: crate::accounts::AccountsState::default(),
            last_cycle: None,
            memory: StatusMemory::default(),
            quiet,
            queries: QueryWatch::default(),
            stops: ApiStopWatch::default(),
            mode_cache: DefaultModeCache::new(),
        }
    }

    /// Ein Takt des Polls (alle 400 ms). Liefert die neue Ansicht.
    pub fn tick(&mut self, now: f64) -> DeckView {
        // Beim Start schon geschehen (`lib.rs`); hier nur für Aufrufer ohne Start.
        self.plan_restore(now);
        self.prune_stale_bindings();
        self.autofocus_new(now);
        self.mark_seen_read(now);
        self.read_files(now);
        // Ohne das Deck verschwundene Agenten: protokollieren und fortsetzen.
        self.apply_session_end(now);
        let steady = self.steady_now(now);
        self.handle_ended(now, steady);
        self.drive_resumes(steady);
        self.drive_remote_ends(steady);
        self.note_server_windows();
        self.drive_restores(now, steady);
        self.hand_holds_to_host();
        // Konten: Anmeldestand, Usage je Konto, bei vollem Standardkonto wechseln.
        self.refresh_accounts(now);
        self.wt.front_login_windows();
        let cycle = self.mode_cycle();
        self.adopt_hook_modes(&cycle);
        let sessions = self.sessions();
        self.services.set_ticket_prefix(&self.ticket_prefix());
        self.services.set_other_sessions(self.other_sessions());
        self.services.set_summary_account(self.summary_account_dir(now));
        self.detected_refs = self.services.detected_refs(&sessions);
        self.settle_moves(now);
        let mut view = self.view(now);
        self.sync_restore(&view, now);
        // Wer auf ein anderes Konto soll und gerade nichts tut, zieht jetzt um.
        self.drive_moves(&view, now);
        self.drive_model_fallback(&view, now);
        for e in self.ext.clone().iter() {
            e.on_tick(self, &view, now);
        }
        // Kurz bevor der Prompt-Cache eines wartenden Agenten abläuft: /compact.
        self.auto_compact(now);
        // Einen Agenten versteckt bereithalten, wenn eine Erweiterung das will.
        self.keep_reserve(now);
        // Ticket/PR und Zusammenfassung offener Agenten im Hintergrund vorwärmen.
        let sessions = self.sessions();
        let settled = self.settled_sessions();
        self.services.prefetch(now, &sessions, &settled, self.lang);
        // Erst jetzt: alles darüber richtet sich nach dem eigenen Status der Chats.
        self.fill_quiet_tiles(&mut view, now);
        view
    }

    /// Die Zeit für Fristen der Warteschlangen: ohne Sprünge der Wanduhr.
    pub fn steady_now(&mut self, now: f64) -> f64 {
        self.steady.at(now, self.mono.map(|f| f()))
    }

    /// `(session_id, cwd)` der angezeigten Agenten.
    pub fn sessions(&self) -> Vec<(String, String)> {
        let field = |st: &SlotState, k: &str| st.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
        self.shown_slots
            .iter()
            .filter_map(|s| self.states.get(s))
            .map(|st| (field(st, "session_id"), field(st, "cwd")))
            .filter(|(sid, _)| !sid.is_empty())
            .collect()
    }

    /// Sessions der angezeigten Agenten, die gerade nicht arbeiten (fertig, wartend,
    /// untätig): für sie lohnt ein neues Lagebild.
    fn settled_sessions(&self) -> Vec<String> {
        self.shown_slots
            .iter()
            .filter_map(|s| self.states.get(s))
            .filter(|st| !deck_core::prompt_cache::WORKING.contains(&st.get("status").and_then(|v| v.as_str()).unwrap_or("")))
            .filter_map(|st| st.get("session_id").and_then(|v| v.as_str()).filter(|s| !s.is_empty()).map(String::from))
            .collect()
    }

    /// Die zuletzt gemeldete Auslastung eines Kontos, Stand dieses Takts.
    pub(crate) fn live_usage(&self, name: &str) -> Option<deck_core::claude::usage_live::Live> {
        *self.live_usage.borrow_mut().entry(name.to_string()).or_insert_with(|| deck_core::claude::usage_live::read(&self.paths.state_dir, name))
    }

    fn read_files(&mut self, now: f64) {
        self.live_usage.get_mut().clear();
        let files = self.state_folder.read(&self.paths.state_dir);
        self.states = files.states;
        self.acc.gaps.note(self.states.keys(), now);
        self.live = files.live;
        self.found = files.tickets;
        // Agenten in WSL melden ihren worktree als Linux-Pfad.
        self.worktrees = files.worktrees.into_iter().map(|(s, p)| {
            let p = self.env_of_slot(&s).to_windows(&p);
            (s, p)
        }).collect();
        // Nur offene Agenten (und wer sich eben erst gemeldet hat, etwa mitten im Neustart):
        // sonst hielte ein längst geschlossener den worktree seines gemergten Branches fest.
        let mut open: std::collections::BTreeSet<String> = self.wt.alive_slots().into_keys().collect();
        open.extend(self.held_for_resume());
        let fresh = |st: &SlotState| deck_core::field::number(st.get("ts")).is_some_and(|ts| now - ts < LEFT_ALONE_S);
        open.extend(self.states.iter().filter(|(_, st)| fresh(st)).map(|(s, _)| s.clone()));
        let live_dirs = open.iter().flat_map(|s| deck_core::deck_view::slot_dirs(s, &self.states, &self.live, &self.worktrees)).collect();
        self.services.set_live_dirs(live_dirs);
        let busy = self.shown_slots.iter().filter_map(|s| self.states.get(s)).any(|st| deck_core::prompt_cache::WORKING.contains(&st.get("status").and_then(|v| v.as_str()).unwrap_or("")));
        self.services.set_update_gate(deck_core::update::enabled(&self.store.settings), busy);
        self.drop_inherited(now);
        for (slot, end) in self.queries.settle(&mut self.states) {
            crate::applog::note(format!("Rückfrage {slot} {} (ohne Hook, aus dem Transcript)", end.label()));
        }
        for (slot, error) in self.stops.settle(&mut self.states) {
            crate::applog::note(format!("Agent {slot}: Antwort endete mit einem API-Fehler ({error}), gilt als fertig (ohne Hook, aus dem Transcript)"));
        }
    }

    /// Meldungen des Vorgängers im selben Slot wegwerfen (`wt::inherited`): der Agent ist
    /// neu, was in seinen Dateien steht, ist älter als seine Shell. Nicht nach einem Umzug
    /// auf ein anderes Konto (`account_moves.rs`): dort ist die neue Shell dieselbe
    /// Session, und nach `--resume` meldet kein Hook sie neu. Die Zustandsdatei bekommt
    /// dann einen frischen Zeitstempel und den Status des neuen claude: es steht an der
    /// Eingabezeile, also idle (auch nach „Jetzt wechseln“ mitten in einer Antwort oder
    /// Rückfrage, die sonst stehen bliebe); eine ungelesene Antwort bleibt ungelesen.
    /// `live.json` verfällt wie sonst, die Statuszeile schreibt sie gleich wieder. Zog er als
    /// Kopie um, nennt die Datei noch die alte Session: ein zweiter Neustart vor der nächsten
    /// Frage setzte sonst die des verlassenen Kontos fort.
    fn drop_inherited(&mut self, now: f64) {
        let ts = |st: Option<&SlotState>| st.and_then(|s| deck_core::field::number(s.get("ts")));
        for (slot, start) in self.wt.started() {
            // Der Agent dort ist älter als sein Fenster hier; alte Meldungen räumt das Öffnen weg.
            if self.wt.env_of(&slot) == Env::Remote {
                continue;
            }
            let stale = deck_core::wt::inherited(ts(self.states.get(&slot)), start);
            // Jünger als die letzte Meldung ist nur die neue Shell: mit ihr endet das Mitnehmen.
            if stale && self.acc.carry.remove(&slot) {
                if let Some(st) = self.states.get_mut(&slot) {
                    st.insert("ts".into(), start.max(now).into());
                    if let Some(sid) = self.acc.sessions.get(&slot) {
                        name_session(st, sid);
                    }
                    if st.get("status").and_then(|v| v.as_str()) != Some("done") {
                        st.insert("status".into(), "idle".into());
                    }
                    st.remove(STOP_ERROR);
                    st.remove(deck_core::quiet_tile::SUBAGENTS);
                    st.insert("activity".into(), "".into());
                    let _ = deck_core::paths::save_json(&deck_core::paths::state_path(&self.paths.state_dir, &slot), &serde_json::Value::Object(st.clone()));
                }
            } else if stale {
                deck_core::slot_state::clear_state(&self.paths.state_dir, &slot);
                self.states.remove(&slot);
                self.slot_mode.remove(&slot);
                self.mode_ts.remove(&slot);
            }
            if deck_core::wt::inherited(ts(self.live.get(&slot)), start) {
                let _ = std::fs::remove_file(deck_core::paths::live_path(&self.paths.state_dir, &slot));
                self.live.remove(&slot);
            }
        }
    }

    /// Shift+Tab-Reihenfolge der Agenten. Steht Bypass als Startmodus in settings.json,
    /// nimmt Claude Code ihn in die Reihenfolge auf. Ändert sie sich, zeigen gemerkte
    /// Modus-Nummern auf falsche Namen: dann vergessen, die Hooks liefern sie neu.
    pub fn mode_cycle(&mut self) -> Vec<String> {
        let bypass = self.mode_cache.get(&self.paths.claude_settings).as_ref().and_then(|v| v.as_str()) == Some(BYPASS_MODE);
        let cycle = mode_cycle(&MODE_CYCLE, bypass);
        if self.last_cycle.as_ref().is_some_and(|c| *c != cycle) {
            self.slot_mode.clear();
            self.mode_ts.clear();
        }
        self.last_cycle = Some(cycle.clone());
        cycle
    }

    /// Ist-Permission-Modus aus den Hooks übernehmen (jede neuere Meldung gewinnt).
    fn adopt_hook_modes(&mut self, cycle: &[String]) {
        for (slot, st) in &self.states {
            let prev = self.mode_ts.get(slot).copied().unwrap_or(0.0);
            if let Some((i, ts)) = adopt_hook_mode(prev, st, cycle) {
                self.slot_mode.insert(slot.clone(), i);
                self.mode_ts.insert(slot.clone(), ts);
            }
        }
    }

    /// Was die App über jedes Fenster weiß, für das Anzeigemodell.
    fn window_infos(&mut self) -> Vec<WindowInfo> {
        let mut out = Vec::new();
        for w in WINDOWS {
            let connected = self.wt.has(w);
            let mut terminals = if connected { self.wt.terminals(w) } else { Vec::new() };
            let (mut screen, mut screen_cols) = if connected { self.wt.screen_rows(w) } else { (Vec::new(), 0) };
            // Ein Agent im Umzug hat kurz kein Fenster: seine Kachel bleibt, wo sie war.
            if connected && let Some(kept) = self.screen_during_move(w) {
                let moving = self.acc.moves.iter().map(|m| &m.slot).filter(|s| Deck::letter(s) == *w && !terminals.contains(s));
                terminals.extend(moving.cloned().collect::<Vec<_>>());
                (screen, screen_cols) = kept;
            }
            out.push(WindowInfo { letter: w.to_string(), connected, terminals, screen, screen_cols });
        }
        out
    }

    /// Die Ansicht aus dem zuletzt gelesenen Stand bauen.
    pub fn view(&mut self, now: f64) -> DeckView {
        let windows = self.window_infos();
        // Konten: die Leiste zeigt die Nutzung des Standardkontos.
        let accounts = self.account_list();
        let default = self.default_account(&accounts);
        let info = self.account_info(&accounts, now);
        let in_flight = self.moves_in_flight();
        let usage = info.get(&default).and_then(|i| i.usage.as_ref()).map(|s| deck_core::claude::usage::usage_view(s, now, self.lang));
        // Branches nur für die Ordner der Agenten, die gleich gezeigt werden.
        let dirs: Vec<String> = windows
            .iter()
            .filter(|w| w.connected)
            .flat_map(|w| w.terminals.iter())
            .flat_map(|slot| {
                let mut d = slot_dirs(slot, &self.states, &self.live, &self.worktrees);
                d.extend(chat_worktree(slot, &self.states, &self.detected_refs));
                d
            })
            .collect();
        let branches = self.services.branches(&dirs, now);
        let prefix = self.ticket_prefix();
        let other_env = self.other_envs(windows.iter().flat_map(|w| w.terminals.iter().cloned()));
        let input = DeckInput {
            windows: &windows,
            store: &self.store,
            home: self.home_win.as_deref(),
            states: &self.states,
            live: &self.live,
            found_tickets: &self.found,
            worktrees: &self.worktrees,
            detected_refs: &self.detected_refs,
            branches: &branches,
            ticket_prefix: &prefix,
            slot_mode: &self.slot_mode,
            mode_cycle: self.last_cycle.as_deref().unwrap_or(&[]),
            active_slot: self.active_slot.as_deref(),
            now,
            lang: self.lang,
            usage,
            accounts: deck_core::accounts::several(&accounts).then_some(deck_core::accounts_view::AccountsInput {
                accounts: &accounts,
                default: &default,
                slots: &self.store.slot_accounts,
                info: &info,
                in_flight: &in_flight,
            }),
            started_in: &self.restore.started_in,
            other_env: &other_env,
        };
        let mut view = build_deck_view(&input, &mut self.memory);
        self.mark_failed_restores(&mut view);
        self.mark_remote(&mut view);
        self.fill_start_modes(&mut view);
        self.shown_slots = view.blocks.iter().flat_map(|b| b.tiles.iter().map(|t| t.slot.clone())).collect();
        self.tile_refs = view.blocks.iter().flat_map(|b| b.tiles.iter()).map(|t| (t.slot.clone(), (t.ticket.clone(), t.pr.clone()))).collect();
        self.refs_files.sync(&self.tile_refs);
        // Die Auswahl gilt einer Kachel, die es gibt; sonst bliebe ein Ring an einem
        // später gleichnamigen Agenten hängen.
        if self.active_slot.as_ref().is_some_and(|a| !self.shown_slots.contains(a)) {
            self.active_slot = None;
        }
        view
    }

    /// Den Modus meldet Claude erst mit der ersten Nachricht. Bis dahin gilt der, mit dem der
    /// Agent startete: bei einem fortgesetzten sein gemerkter, sonst der aus den Einstellungen
    /// seiner Umgebung. Sind die nicht zu lesen, bleibt er leer.
    fn fill_start_modes(&mut self, view: &mut DeckView) {
        let mut start_mode = |file: &std::path::Path| self.mode_cache.get(file).as_ref().and_then(|v| v.as_str()).map(deck_mode);
        let default = start_mode(&self.paths.claude_settings);
        let other = self.other_settings.as_deref().and_then(start_mode);
        let snap = self.restore.tracker.snapshot();
        for t in view.blocks.iter_mut().flat_map(|b| b.tiles.iter_mut()).filter(|t| t.mode.is_empty()) {
            let kept = snap.chat(&t.slot).and_then(|c| c.mode.clone());
            let start = if [self.wt.default_env(), Env::Remote].contains(&self.wt.env_of(&t.slot)) { &default } else { &other };
            t.mode = kept.or_else(|| start.clone()).unwrap_or_default();
        }
    }

    /// Projektkürzel für Tickets: das einer Erweiterung, sonst leer (dann zählen nur
    /// ausgeschriebene Keys wie `ABC-123`).
    pub fn ticket_prefix(&self) -> String {
        self.ext.ticket_prefix(&self.store.settings)
    }

    /// Zustand eines Slots aus dem letzten Takt.
    pub fn state_of(&self, slot: &str) -> Option<&SlotState> {
        self.states.get(slot)
    }

    /// Der Buchstabe eines Slots (`B3` → `B`).
    pub fn letter(slot: &str) -> String {
        slot.chars().take(1).collect()
    }
}

/// Session und Transcript einer Zustandsdatei auf `sid` umstellen (die Kopie liegt daneben).
fn name_session(st: &mut SlotState, sid: &str) {
    if st.get("session_id").and_then(|v| v.as_str()) == Some(sid) {
        return;
    }
    let copy = st.get("transcript").and_then(|v| v.as_str()).map(|t| std::path::Path::new(t).with_file_name(format!("{sid}.jsonl")).to_string_lossy().into_owned());
    if let Some(t) = copy {
        st.insert("transcript".into(), t.into());
    }
    st.insert("session_id".into(), sid.into());
}
