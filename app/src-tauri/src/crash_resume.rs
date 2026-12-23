//! Abgestürzte Agenten fortsetzen: die App-Seite von `deck_core::crash_resume`.
//!
//! Je Takt: tote Pane-Shells vom Host abholen, beurteilen, eine Zeile ins Protokoll,
//! Fortsetzungen in die Warteschlange. Dann die Warteschlange antreiben: zur fälligen
//! Zeit das Fenster mit `claude --resume` öffnen und warten, bis seine Shell sich meldet.

use deck_core::agent_flags::flags;
use deck_core::crash_resume::{Pending, Step, Verdict, continue_prompt, judge, log_line, status_text};
use deck_core::restore::{AfterEnd, after_end, died_together};

use crate::applog::note;
use crate::deck::Deck;

impl Deck {
    /// Tote Agenten beurteilen und Fortsetzungen einplanen. Nach `read_files`: die
    /// Zustandsdatei des Toten liegt dann noch vor. `steady` für die Fristen, `now` fürs Abbild.
    pub fn handle_ended(&mut self, now: f64, steady: f64) {
        let ended = self.wt.drain_ended();
        if ended.is_empty() {
            return;
        }
        // Windows beendet beim Herunterfahren alle Fenster: kein Absturz, nichts fortsetzen,
        // das Abbild der Chats (`restore.rs`) hält sie für den nächsten Start fest.
        if self.session_ending() {
            let names: Vec<String> = ended.iter().filter(|e| !e.by_deck).map(|e| e.slot.clone()).collect();
            if !names.is_empty() {
                note(format!("Sitzungsende: {} beendet, bleiben für das Wiederherstellen gemerkt", names.join(", ")));
            }
            return;
        }
        let idle = self.desktop.input_idle_s();
        let together = died_together(&ended);
        let mut batch = Vec::new();
        let mut kept = Vec::new();
        for e in ended {
            let st = self.states.get(&e.slot);
            let running = self.running_state(&e.slot);
            let open = self.wt.has(&Deck::letter(&e.slot));
            let v = judge(&e, running.as_ref(), idle, open, &mut self.resume_memo, steady);
            let status = status_text(st);
            match &v {
                // Nach einem Neustart mitten im Umzug öffnet ihn schon das Wiederherstellen.
                Verdict::Resume(_) if self.restore.queue.holds().contains(&e.slot) => {}
                Verdict::Resume(plan) => {
                    let mut plan = plan.clone();
                    plan.cwd = self.start_dir_of(&e.slot, None);
                    let mut p = Pending::new(plan);
                    // Das Fenster eines unterbrochenen Umzugs kann noch kommen: erst darauf warten.
                    if e.restart_cut.is_some_and(|c| c.launched) {
                        p.launched_as(Some(e.slot.clone()), steady);
                    }
                    self.resumes.push(p);
                }
                _ => {}
            }
            match after_end(&v, together) {
                AfterEnd::Grace => self.restore_closed_by_user(&e.slot, now),
                AfterEnd::Keep => {
                    self.restore.tracker.keep(&e.slot);
                    kept.push(e.slot.clone());
                }
                AfterEnd::Forget => {}
            }
            batch.push((e, status, v));
        }
        if let Some(line) = log_line(&batch, idle) {
            let kept = if kept.is_empty() { String::new() } else { format!("; bis zum nächsten Start im Abbild: {}", kept.join(", ")) };
            note(format!("{line}{kept}"));
        }
    }

    /// Die Warteschlange der Fortsetzungen einen Schritt weiter (`now` von der Uhr ohne Sprünge).
    pub fn drive_resumes(&mut self, now: f64) {
        // Windows Terminal geht beim Herunterfahren oft vor der Meldung ans Deck zu: schon
        // eingeplante Fortsetzungen warten, bis die Sitzung doch weiterläuft.
        if self.resumes.is_empty() || self.session_ending() {
            return;
        }
        let alive: Vec<String> = self.wt.alive_slots().into_keys().collect();
        let mut keep = Vec::new();
        for mut p in std::mem::take(&mut self.resumes) {
            match p.step(now, |s| alive.iter().any(|a| a == s)) {
                Step::Wait => keep.push(p),
                Step::Launch => {
                    let name = self.launch_resume(&p, now);
                    p.launched_as(name, now);
                    keep.push(p);
                }
                Step::Confirmed(name) => note(format!("{name} fortgesetzt (Session {}, vorher {})", short(&p.plan.session_id), p.plan.slot)),
                Step::GiveUp => note(format!(
                    "{} nicht fortgesetzt: nach {} Versuchen kein Fenster (Session {})",
                    p.plan.slot,
                    p.tries,
                    short(&p.plan.session_id)
                )),
            }
        }
        self.resumes = keep;
    }

    /// Zustand des Slots mit Modell und Effort aus der statusLine (`with_running_flags`).
    pub(crate) fn running_state(&self, slot: &str) -> Option<deck_core::slot_state::SlotState> {
        deck_core::slot_state::with_running_flags(self.states.get(slot), self.live.get(slot))
    }

    /// Die Flag-Zeile zum Fortsetzen einer Session: Modell, Effort und Modus wie zuletzt
    /// gemeldet, ohne Meldung wie beim ＋ (auch für den Umzug auf ein anderes Konto).
    pub(crate) fn resume_flags(&self, session_id: &str, model: Option<&str>, effort: Option<&str>, mode: Option<&str>) -> String {
        let model = deck_core::agent_flags::resume_model(model, self.chosen_model().as_deref());
        let effort = effort.map(String::from).or_else(|| self.chosen_effort().map(String::from));
        flags(Some(session_id), model.as_deref(), effort.as_deref(), mode)
    }

    /// Das Fenster öffnen, unter dem Konto, unter dem der Agent lief.
    fn launch_resume(&mut self, p: &Pending, now: f64) -> Option<String> {
        let plan = &p.plan;
        let win = Deck::letter(&plan.slot);
        let args = self.resume_flags(&plan.session_id, plan.model.as_deref(), plan.effort.as_deref(), plan.mode.as_deref());
        let prompt = plan.nudge.then(|| continue_prompt(self.lang));
        let accounts = self.account_list();
        let running = self.running_account(&plan.slot, &accounts);
        let account = self.launch_account(&running, &accounts);
        let env = self.wt.env_of(&plan.slot);
        let name = self.wt.resume_agent(env, &win, &plan.slot, plan.cwd.as_deref(), &args, prompt, account.as_ref());
        if let Some(n) = &name {
            self.note_started_in(n, plan.cwd.as_deref(), &win);
            self.resume_memo.record(&plan.session_id, now);
            // Bekam er einen anderen Slot-Namen, zieht sein Konto-Eintrag mit.
            if *n != plan.slot {
                let entry = self.store.slot_accounts.get(&plan.slot).cloned();
                self.store.set_slot_account(&plan.slot, None);
                self.store.set_slot_account(n, entry);
                let memo = self.store.slot_models.get(&plan.slot).cloned();
                self.store.set_slot_model(&plan.slot, None);
                self.store.set_slot_model(n, memo);
            }
            // Nach dem Fortsetzen meldet kein Hook die Session neu.
            self.acc.sessions.insert(n.clone(), plan.session_id.clone());
        } else {
            note(format!("{}: Fortsetzen nicht gestartet (Block {win} nicht verbunden oder Flags unbrauchbar)", plan.slot));
        }
        name
    }

    /// Slots, die für ein Fortsetzen (auch nach einem Neustart, `restore.rs`) frei
    /// gehalten werden: der worktree-Sweep soll ihre worktrees in der Wartezeit nicht für
    /// verwaist halten, die Ablage sie nicht austragen.
    pub fn held_for_resume(&self) -> Vec<String> {
        self.resumes.iter().flat_map(Pending::holds).chain(self.restore.queue.holds()).collect()
    }

    /// Dem Host die gehaltenen Namen geben: ein neuer Agent (＋, Reserve) bekäme sonst den
    /// Namen eines Chats, der gleich wiederkommt, und nähme dessen Konto und Platz.
    pub fn hand_holds_to_host(&mut self) {
        let held = self.held_for_resume().into_iter().collect();
        self.wt.set_held(held);
    }
}

fn short(sid: &str) -> &str {
    sid.get(..8).unwrap_or(sid)
}
