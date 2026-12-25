//! Mehrere Claude-Konten aus Sicht des Decks: Bestand, Anmeldestand, Standard, und was die
//! Befehle der Oberfläche auslösen. Die Regeln stehen in `deck_core::accounts`,
//! `account_rules`, `account_choice` und `account_limit`, die Ordner legt `deck_services::account_dirs` an,
//! den Umzug eines Agenten macht `account_moves.rs`, das Menü der Kachel `account_menu.rs`.
//!
//! Bei Agenten in WSL gibt es nur das Hauptkonto: die Ordner der weiteren Konten leben von
//! Junctions und davon, dass das Startskript `CLAUDE_CONFIG_DIR` setzt; beides ist der
//! Windows-Weg. Die Befehle lehnen dort ab, die Ansicht trägt keine Konten.
//!
//! Ins Protokoll kommen Ids, Namen und Slots, nie E-Mail-Adressen oder Pfade.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use deck_core::account_limit::AutoMemo;
use deck_core::account_rules::{agent_account, fresh, with_pin, without_pin_to};
use deck_core::accounts::{self, Account, MAIN};
use deck_core::accounts_view::{AccountInfo, AccountsInput};
use deck_core::view::AccountView;
use deck_core::wt_spec::LaunchAccount;
use deck_services::background::{BackgroundChats, ClaudeBackground};
use deck_services::account_dirs::{AccountDirs, CLAUDE_JSON, CREDENTIALS, DiskAccountDirs, SignIn};

use crate::account_moves::{Landed, Move};
use crate::applog::note;
use crate::deck::Deck;

/// So oft (s) liest das Deck den Anmeldestand der Konten: zwei kleine Dateien je Konto.
const STATUS_EVERY_S: f64 = 2.0;

/// Was das Deck über die Konten im Kopf behält.
pub struct AccountsState {
    /// Dateiarbeit an den Konto-Ordnern (Tests: Attrappe).
    pub dirs: Arc<dyn AccountDirs>,
    /// Anmeldestand je Konto, zuletzt gelesen.
    pub status: HashMap<String, SignIn>,
    status_ts: f64,
    /// Agenten, deren Fenster gerade unter einem anderen Konto neu aufgeht.
    pub moves: Vec<Move>,
    /// Slots, deren Zustandsdatei einen Umzug überdauert: dieselbe Session, neue Shell
    /// (`Deck::drop_inherited` hielte sie sonst für die des Vorgängers).
    pub carry: HashSet<String>,
    /// Slot → zuletzt fortgesetzte Session. Nach einem Fortsetzen meldet kein Hook die
    /// Session neu; ohne das Gedächtnis startete ein zweiter Umzug frisch.
    pub sessions: HashMap<String, String>,
    /// Welche fälligen Konten das Deck schon von selbst verlassen hat.
    pub auto: AutoMemo,
    /// Umzüge, die gerade nicht gehen (Ziel nicht angemeldet, Start abgelehnt): je Slot
    /// einmal protokolliert.
    pub blocked: HashSet<String>,
    /// Fällige Umzüge, die warten, mit Grund (`deck_core::account_wait`).
    pub waits: deck_core::account_wait::MoveWaits,
    /// Ziel je Slot und seit wann: ein Umzug beginnt erst, wenn es eine Weile hielt.
    pub settle: deck_core::account_settle::TargetSettle,
    /// Agenten, deren Zustandsdatei gerade kurz fehlt: sie ziehen nicht um.
    pub gaps: deck_core::account_settle::ReportGaps,
    /// Seit wann nur noch ein Unteragent arbeitet (eine neue Frage steht erst kurz danach im Transcript).
    pub helpers: deck_core::account_settle::TargetSettle,
    /// Seit wann die Hauptantwort auf einem fälligen Konto läuft (`DUE_REPLY_WAIT_S`).
    pub reply: deck_core::account_settle::TargetSettle,
    /// Eben gelandete Umzüge, deren claude noch geprüft wird (`Deck::check_landed`).
    pub landed: Vec<Landed>,
    /// Wie oft das Fortsetzen nach einem Umzug in diesem Lauf scheiterte.
    pub failed_resumes: u32,
    /// Slot → frühester nächster Versuch, nachdem sich ein Agent nicht beenden ließ.
    pub retry_after: HashMap<String, f64>,
    /// Slots, die rechts in der Ablage liegen: sie ziehen erst um, wenn sie zurück sind.
    pub resting: HashSet<String>,
    /// Hintergrund-Chats finden und beenden (Tests: Attrappe).
    pub background: Arc<dyn BackgroundChats>,
    /// Slots, deren Hintergrund-Chat gerade beendet wird (`background_chats.rs`).
    pub stopping: HashMap<String, crate::background_chats::StopResult>,
    /// „Jetzt wechseln“, während der Hintergrund-Chat noch endet: danach nicht mehr warten.
    pub forced: HashSet<String>,
    /// Ausweichen auf ein anderes Modell (`model_fallback.rs`).
    pub model: crate::model_fallback::ModelWatch,
    /// Welchem Konto die Agenten auf dem Server folgen (`server_accounts.rs`).
    pub on_server: std::collections::BTreeMap<String, String>,
    /// Umzüge auf dem Server, die er noch nicht bestätigt hat.
    pub unconfirmed: HashMap<String, crate::server_accounts::Unconfirmed>,
    /// Alte Festlegungen auf dem Server wurden in diesem Lauf gelöst.
    pub freed: bool,
    /// Die Verknüpfungen der Konto-Ordner wurden in diesem Lauf schon nachgepflegt.
    repaired: bool,
    /// Die Kontenliste, wie das Einstellungsfenster sie zuletzt bekam.
    shown: Vec<AccountView>,
}

impl Default for AccountsState {
    fn default() -> Self {
        AccountsState {
            dirs: Arc::new(DiskAccountDirs),
            status: HashMap::new(),
            status_ts: f64::NEG_INFINITY,
            moves: Vec::new(),
            carry: HashSet::new(),
            sessions: HashMap::new(),
            auto: AutoMemo::default(),
            blocked: HashSet::new(),
            waits: Default::default(),
            settle: Default::default(),
            gaps: Default::default(),
            helpers: Default::default(),
            reply: Default::default(),
            landed: Vec::new(),
            failed_resumes: 0,
            retry_after: HashMap::new(),
            resting: HashSet::new(),
            background: Arc::new(ClaudeBackground),
            stopping: HashMap::new(),
            forced: HashSet::new(),
            model: Default::default(),
            on_server: Default::default(),
            unconfirmed: HashMap::new(),
            freed: false,
            repaired: false,
            shown: Vec::new(),
        }
    }
}

impl Deck {
    /// Gibt es hier überhaupt mehrere Konten? Nicht bei Agenten in WSL.
    pub fn accounts_enabled(&self) -> bool {
        self.env.wsl().is_none()
    }

    /// Alle Konten, das Hauptkonto zuerst; in WSL nur dieses.
    pub fn account_list(&self) -> Vec<Account> {
        let main = self.paths.claude_dir();
        if self.accounts_enabled() {
            accounts::list(&self.store.settings, &main, self.lang)
        } else {
            accounts::list(&serde_json::Map::new(), &main, self.lang)
        }
    }

    pub fn default_account(&self, list: &[Account]) -> String {
        accounts::default_id(&self.store.settings, list)
    }

    /// Anmeldung und `.claude.json` (Hauptkonto: neben seinem Ordner, sonst darin).
    pub(crate) fn account_files(&self, a: &Account) -> (PathBuf, PathBuf) {
        let json = if a.id == MAIN { self.paths.claude_json.clone() } else { a.dir.join(CLAUDE_JSON) };
        (a.dir.join(CREDENTIALS), json)
    }

    fn signed_in(&self, id: &str) -> bool {
        self.acc.status.get(id).is_some_and(|s| s.signed_in)
    }

    /// Was die Ansicht über jedes Konto braucht: Anmeldung, E-Mail, Nutzung.
    pub fn account_info(&self, list: &[Account], now: f64) -> HashMap<String, AccountInfo> {
        list.iter()
            .map(|a| {
                let st = self.acc.status.get(&a.id).cloned().unwrap_or_default();
                let live = self.live_usage(self.live_name(&a.id));
                let polled = self.services.account_snapshot(&a.id);
                let usage = match (&polled, &live) {
                    (Some(p), Some(l)) => Some(deck_core::claude::usage_live::freshen(p, l, now)),
                    _ => polled,
                };
                let model_hits = self.acc.model.hits_on(&a.id, usage.as_ref());
                (a.id.clone(), AccountInfo { signed_in: st.signed_in, mail: st.mail, usage, live, model_hits })
            })
            .collect()
    }

    /// Unter welchem Namen die Agenten dieses Kontos ihre Auslastung melden.
    fn live_name<'a>(&self, id: &'a str) -> &'a str {
        if id == MAIN && self.env.wsl().is_some() { deck_core::claude::usage_live::WSL_LOGIN } else { id }
    }

    /// Slots im Umzug mit ihrem Zielkonto, für die Ansicht.
    pub fn moves_in_flight(&self) -> HashMap<String, String> {
        self.acc.moves.iter().map(|m| (m.slot.clone(), m.in_flight())).collect()
    }

    /// Die Kontenliste für das Einstellungsfenster (auch mit nur einem Konto; in WSL leer).
    pub fn account_views(&self) -> Vec<AccountView> {
        if !self.accounts_enabled() {
            return Vec::new();
        }
        let list = self.account_list();
        let (default, info, in_flight) = (self.default_account(&list), self.account_info(&list, crate::now()), self.moves_in_flight());
        let input = AccountsInput { accounts: &list, default: &default, slots: &self.store.slot_accounts, info: &info, in_flight: &in_flight, on_server: &self.acc.on_server };
        input.views(&self.shown_slots, crate::now(), self.lang)
    }

    /// Neuer Stand der Kontenliste (Anmeldung, Zahlen, Umzug)? Das Einstellungsfenster hört
    /// sonst nur auf Antworten seiner eigenen Befehle.
    pub fn accounts_changed(&mut self) -> bool {
        let views = self.account_views();
        if views == self.acc.shown {
            return false;
        }
        self.acc.shown = views;
        true
    }

    /// Unter diesem Konto läuft der Agent im Slot (ein entferntes zählt als Hauptkonto).
    pub fn running_account(&self, slot: &str, list: &[Account]) -> String {
        agent_account(self.store.slot_accounts.get(slot), MAIN, list).running
    }

    /// Das Konto für einen Start: Ordner und Name für die Spec. `None`, solange es nur ein
    /// Konto gibt (dann startet alles wie ohne Konten). Vor dem Start unter einem weiteren
    /// Konto werden dessen Verknüpfungen nachgepflegt.
    pub fn launch_account(&self, id: &str, list: &[Account]) -> Option<LaunchAccount> {
        let account = self.account_spec(id, list)?;
        if account.id != MAIN {
            self.repair_links(accounts::resolve(list, id));
        }
        Some(account)
    }

    /// Wie [`Deck::launch_account`], ohne die Platte (Rezept der Reserve, alle 2 s verglichen).
    pub fn account_spec(&self, id: &str, list: &[Account]) -> Option<LaunchAccount> {
        if !accounts::several(list) {
            return None;
        }
        let a = accounts::resolve(list, id);
        Some(LaunchAccount {
            id: a.id.clone(),
            config_dir: (a.id != MAIN).then(|| a.dir.to_string_lossy().into_owned()),
            label: Some(a.label.clone()),
        })
    }

    fn repair_links(&self, a: &Account) {
        if let Some(what) = self.acc.dirs.repair(&self.paths.claude_dir(), &a.dir).summary() {
            note(format!("Konto {} ({}): {what}", a.id, a.label));
        }
    }

    /// Je Takt: Verknüpfungen nachpflegen, Anmeldestand lesen, Poller anpassen, wechseln.
    pub fn refresh_accounts(&mut self, now: f64) {
        let list = self.account_list();
        if !self.accounts_enabled() {
            self.tell_server_accounts();
            self.follow_server(&list, now);
            return;
        }
        self.pin_wsl_agents();
        if !self.acc.repaired {
            self.acc.repaired = true;
            list.iter().filter(|a| a.id != MAIN).for_each(|a| self.repair_links(a));
            if accounts::several(&list) {
                note(format!("Konten: {} (Standard {})", list.iter().map(|a| a.id.as_str()).collect::<Vec<_>>().join(", "), self.default_account(&list)));
            }
        }
        if !(0.0..STATUS_EVERY_S).contains(&(now - self.acc.status_ts)) {
            self.read_sign_ins(&list, now);
        }
        self.tell_server_accounts();
        self.follow_server(&list, now);
        let want: Vec<(String, PathBuf)> =
            list.iter().filter(|a| a.id != MAIN && self.signed_in(&a.id)).map(|a| (a.id.clone(), a.dir.clone())).collect();
        self.services.sync_account_usage(self.lang, &want);
        if accounts::several(&list) {
            self.switch_when_due(&list, now);
        }
    }

    /// Anmeldestand aller Konten neu lesen; ein Wechsel steht im Protokoll.
    fn read_sign_ins(&mut self, list: &[Account], now: f64) {
        self.acc.status_ts = now;
        let mut status = HashMap::new();
        for a in list {
            let (cred, json) = self.account_files(a);
            let st = self.acc.dirs.sign_in(&cred, &json);
            if let Some(before) = self.acc.status.get(&a.id)
                && before.signed_in != st.signed_in
            {
                note(format!("Konto {} ({}): {}", a.id, a.label, if st.signed_in { "angemeldet" } else { "nicht mehr angemeldet" }));
            }
            status.insert(a.id.clone(), st);
        }
        self.acc.status = status;
    }

    pub(crate) fn only_windows(&self) -> Result<(), String> {
        if self.accounts_enabled() {
            return Ok(());
        }
        Err(self.lang.l("Mehrere Konten gibt es nur mit Agenten unter Windows.", "Several accounts only work with agents on Windows.").into())
    }

    pub(crate) fn known(&self, id: &str) -> Result<(Vec<Account>, Account), String> {
        let list = self.account_list();
        match list.iter().find(|a| a.id == id).cloned() {
            Some(a) => Ok((list, a)),
            None => Err(self.lang.l("Dieses Konto gibt es nicht.", "This account does not exist.").into()),
        }
    }

    /// Ein weiteres Konto taugt erst nach seiner Anmeldung als Ziel. Das Hauptkonto immer:
    /// es ist die Einrichtung des Rechners selbst, auch ohne `.credentials.json` (Anmeldung
    /// über einen API-Schlüssel), und zu ihm muss man jederzeit zurückkönnen.
    pub(crate) fn must_be_signed_in(&mut self, list: &[Account], a: &Account) -> Result<(), String> {
        self.read_sign_ins(list, crate::now());
        if a.id == MAIN || self.signed_in(&a.id) {
            return Ok(());
        }
        Err(if self.lang.is_english() { format!("{} is not signed in.", a.label) } else { format!("{} ist nicht angemeldet.", a.label) })
    }

    pub(crate) fn must_be_usable_for(&mut self, slot: &str, list: &[Account], a: &Account) -> Result<(), String> {
        if self.on_server(slot) { self.must_be_signed_in_there(a) } else { self.must_be_signed_in(list, a) }
    }

    /// Das Standardkonto setzen: neue Agenten starten darunter, alle nicht festgelegten
    /// ziehen um, sobald ihre Antwort zu Ende ist.
    pub fn set_default_account(&mut self, id: &str) -> Result<(), String> {
        self.only_windows()?;
        let (list, a) = self.known(id)?;
        self.must_be_signed_in(&list, &a)?;
        let before = self.default_account(&list);
        if before != a.id {
            accounts::set_default(&mut self.store.settings, &a.id);
            self.store.save_settings();
            note(format!("Konto: Standard von {before} auf {} ({}) gesetzt", a.id, a.label));
        }
        Ok(())
    }

    /// Einen Agenten auf ein Konto festlegen (`id`) oder ihn wieder dem Standard folgen
    /// lassen (`None`).
    pub fn set_agent_account(&mut self, slot: &str, id: Option<&str>) -> Result<(), String> {
        self.only_windows()?;
        if self.wt.env_of(slot) == deck_core::restore::Env::Wsl {
            return Err(if self.lang.is_english() { format!("Agent {slot} runs in WSL, always under the main account.") } else { format!("Agent {slot} läuft in WSL, immer unter dem Hauptkonto.") });
        }
        if !self.wt.alive_slots().contains_key(slot) {
            return Err(if self.lang.is_english() { format!("Agent {slot} is not open.") } else { format!("Agent {slot} ist nicht offen.") });
        }
        if let Some(id) = id {
            let (list, a) = self.known(id)?;
            self.must_be_usable_for(slot, &list, &a)?;
        }
        let next = with_pin(self.store.slot_accounts.get(slot), id);
        if self.store.slot_accounts.get(slot) != next.as_ref() {
            note(format!("Agent {slot}: {}", id.map_or_else(|| "folgt dem Standardkonto".to_string(), |id| format!("auf Konto {id} festgelegt"))));
        }
        self.store.set_slot_account(slot, next);
        Ok(())
    }

    /// Ein neues Konto anlegen: Ordner, Eintrag, Anmeldefenster. Liefert seine Id. Bis die
    /// Anmeldung durch ist, steht es als nicht angemeldet in der Liste.
    pub fn add_account(&mut self) -> Result<String, String> {
        self.only_windows()?;
        let id = accounts::next_id(&self.store.settings);
        let dir = accounts::dir_for(&self.paths.app_dir, &id);
        let report = self.acc.dirs.create(&self.paths.claude_dir(), &self.paths.claude_json, &dir).map_err(|e| {
            note(format!("Konto {id}: Ordner nicht angelegt ({:?})", e.kind()));
            self.lang.l("Der Ordner für das Konto ließ sich nicht anlegen.", "The folder for the account could not be created.").to_string()
        })?;
        // „Konto 2“, „Konto 3“ …: die erste Nummer, die noch kein Konto trägt.
        let list = self.account_list();
        let label = (list.len()..).map(|i| accounts::default_label(i, self.lang)).find(|l| !list.iter().any(|a| a.label == *l)).unwrap_or_default();
        accounts::add(&mut self.store.settings, &id, &label, &dir);
        self.store.save_settings();
        note(format!("Konto {id} ({label}) angelegt{}", report.summary().map(|s| format!(": {s}")).unwrap_or_default()));
        self.acc.status_ts = f64::NEG_INFINITY;
        self.wt.launch_login(&id, Some(&dir.to_string_lossy()), &label, self.lang.is_english());
        Ok(id)
    }

    /// Das Anmeldefenster eines Kontos (noch einmal) öffnen.
    pub fn sign_in_account(&mut self, id: &str) -> Result<(), String> {
        self.only_windows()?;
        let (_, a) = self.known(id)?;
        let dir = (a.id != MAIN).then(|| a.dir.to_string_lossy().into_owned());
        if a.id != MAIN {
            self.repair_links(&a);
        }
        note(format!("Konto {} ({}): Anmeldefenster geöffnet", a.id, a.label));
        self.acc.status_ts = f64::NEG_INFINITY;
        self.wt.launch_login(&a.id, dir.as_deref(), &a.label, self.lang.is_english());
        Ok(())
    }

    /// Den Namen eines Kontos setzen (höchstens acht Zeichen).
    pub fn rename_account(&mut self, id: &str, label: &str) -> Result<(), String> {
        self.only_windows()?;
        let (_, a) = self.known(id)?;
        let label = accounts::clean_label(label, self.lang)?;
        if label != a.label {
            accounts::rename(&mut self.store.settings, &a.id, &label);
            self.store.save_settings();
            note(format!("Konto {}: heißt jetzt {label}", a.id));
        }
        Ok(())
    }

    /// Ein Konto entfernen samt Ordner. Abgelehnt für das Hauptkonto, das Standardkonto und
    /// solange ein offener Agent darunter läuft. Festlegungen darauf lösen sich.
    pub fn remove_account(&mut self, id: &str) -> Result<(), String> {
        self.only_windows()?;
        let (list, a) = self.known(id)?;
        if a.id == MAIN {
            return Err(self.lang.l("Das erste Konto bleibt.", "The first account stays.").into());
        }
        if self.default_account(&list) == a.id {
            return Err(self.lang.l("Das Standardkonto lässt sich nicht entfernen. Erst ein anderes zum Standard machen.", "The default account cannot be removed. Make another one the default first.").into());
        }
        let alive: Vec<String> = self.wt.alive_slots().into_keys().collect();
        let used = alive.iter().filter(|s| self.running_account(s, &list) == a.id).count() + self.acc.moves.iter().filter(|m| m.to == a.id).count();
        if used > 0 {
            return Err(accounts::in_use_text(&a.label, used, self.lang));
        }
        match self.acc.dirs.remove(&a.dir) {
            Ok(()) => {}
            // Ein Ordner, den das Deck nicht angelegt hat (Pfad von Hand eingetragen): er
            // bleibt liegen, das Konto geht trotzdem aus der Liste.
            Err(e) if e.kind() == std::io::ErrorKind::InvalidInput => note(format!("Konto {}: Ordner gehört nicht dem Deck und bleibt liegen", a.id)),
            Err(e) => {
                note(format!("Konto {}: Ordner nicht entfernt ({:?})", a.id, e.kind()));
                return Err(self.lang.l("Der Ordner des Kontos ließ sich nicht entfernen.", "The folder of the account could not be removed.").into());
            }
        }
        accounts::remove(&mut self.store.settings, &a.id);
        self.store.save_settings();
        // Wer darauf festgelegt war, folgt wieder dem Standard; Einträge längst
        // geschlossener Slots unter diesem Konto fallen weg.
        let entries: Vec<(String, deck_core::accounts::SlotAccount)> = self.store.slot_accounts.iter().map(|(s, e)| (s.clone(), e.clone())).collect();
        for (slot, e) in entries {
            let next = if e.account == a.id { fresh(MAIN) } else { without_pin_to(&e, &a.id) };
            self.store.set_slot_account(&slot, next);
        }
        self.services.drop_account_usage(&a.id);
        self.acc.status.remove(&a.id);
        note(format!("Konto {} ({}) entfernt", a.id, a.label));
        Ok(())
    }
}
