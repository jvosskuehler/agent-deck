//! Der Aufseher eines Arbeiters: Konto wählen, Slot-Junction setzen, claude starten,
//! Ausgabe mitlesen, Zustand schreiben, Konto wechseln, nach Absturz fortsetzen, aufräumen.
//! Die Regeln stehen in `deck_core::worker`; hier ist nur der Ablauf.

use std::time::Duration;

use deck_core::account_choice::{Choice, target_with_models};
use deck_core::worker::args::{Spec, claude_args, user_line};
use deck_core::worker::event::{Event, parse};
use deck_core::worker::progress::{Ending, Progress};
use deck_core::worker::record::{Phase, Proc, WorkerRecord};
use deck_core::claude::usage_live::Live;
use deck_core::worker::rules::{RESUME_PROMPT, Restarts, due, from_left_account, hold, switch_to_with, wait_seconds};
use serde_json::json;

use super::files::{log_event, remove_run_files, take_inbox, take_switch_request, write_record, write_result};
use super::places::Places;
use super::sys::{AccountInfo, ClaudeProc, Clock, Launcher, Ledger, Line, Links};

const TICK: Duration = Duration::from_secs(1);
/// So oft prüft der Aufseher die Auslastung auch ohne neue Antwort (Poller-Cache).
const CHECK_EVERY_S: f64 = 60.0;
/// Ereignisse, die zu oft kommen, um sie ins Protokoll zu schreiben.
const QUIET: &[&str] =
    &["assistant", "user", "stream_event", "system/thinking_tokens", "system/task_progress", "system/hook_started", "system/hook_response"];

pub struct World<'a> {
    pub places: &'a Places,
    pub links: &'a dyn Links,
    pub launcher: &'a dyn Launcher,
    pub ledger: &'a dyn Ledger,
    pub clock: &'a dyn Clock,
}

/// Den Arbeiter `spec` bis zum Ende führen; `me` ist der Aufseher selbst.
pub fn supervise(world: &World, spec: &Spec, me: Proc) -> Phase {
    let now = world.clock.now();
    let rec = WorkerRecord {
        name: spec.name.clone(),
        supervisor: Some(me),
        slot: world.places.slot(&spec.name).to_string_lossy().into_owned(),
        cwd: spec.cwd.clone(),
        model: spec.model.clone(),
        started_at: now,
        updated_at: now,
        result_file: world.places.result(&spec.name).to_string_lossy().into_owned(),
        ..WorkerRecord::default()
    };
    let mut sv = Supervisor { world, spec, rec, progress: Progress::default(), restarts: Restarts::default(), checked_at: now, last_live: None, left: None, hold: false };
    sv.save();
    let phase = sv.run();
    sv.finish(phase)
}

struct Supervisor<'a> {
    world: &'a World<'a>,
    spec: &'a Spec,
    rec: WorkerRecord,
    progress: Progress,
    restarts: Restarts,
    checked_at: f64,
    /// Letzter Stand des jetzigen Kontos aus einer Antwort.
    last_live: Option<Live>,
    /// Letzter Stand des verlassenen Kontos und wann es verlassen wurde.
    left: Option<(Live, f64)>,
    /// Fällig ohne Ziel: keine neue Runde, nach der Antwort auf den Reset warten.
    hold: bool,
}

impl Supervisor<'_> {
    fn now(&self) -> f64 {
        self.world.clock.now()
    }

    fn save(&mut self) {
        self.rec.updated_at = self.now();
        let _ = write_record(self.world.places, &self.rec);
    }

    fn log(&self, kind: &str, fields: serde_json::Value) {
        log_event(self.world.places, &self.spec.name, self.now(), kind, fields);
    }

    fn fail(&mut self, why: &str) -> Phase {
        self.rec.error = Some(why.to_string());
        Phase::Failed
    }

    fn run(&mut self) -> Phase {
        let mut pinned = self.spec.account.clone();
        loop {
            let account = match self.choose(pinned.take()) {
                Ok(a) => a,
                Err(why) => return self.fail(&why),
            };
            if let Err(why) = self.point_slot(&account) {
                return self.fail(&why);
            }
            let resume = self.progress.session_id.clone();
            let args = claude_args(self.spec, resume.as_deref());
            let slot = self.world.places.slot(&self.spec.name);
            let mut proc = match self.world.launcher.spawn(&args, self.spec.cwd.as_ref(), &slot) {
                Ok(p) => p,
                Err(e) => return self.fail(&format!("claude startet nicht: {e}")),
            };
            self.rec.claude = Some(proc.proc());
            self.rec.phase = Phase::Running;
            self.save();
            self.log("spawn", json!({"pid": proc.proc().pid, "account": self.rec.account, "resume": resume.is_some()}));
            let message = if resume.is_some() { RESUME_PROMPT } else { self.spec.prompt.as_str() };
            if proc.send(&user_line(message)).is_ok() {
                self.progress.sent();
                self.watch(proc.as_mut());
            }
            let code = proc.wait_exit();
            self.rec.claude = None;
            self.rec.exit_code = code;
            self.log("exit", json!({"code": code}));
            self.hold = false;
            match self.progress.ending_on(self.account_due()) {
                Ending::Done => return Phase::Done,
                Ending::Failed => return self.fail("claude meldet einen Fehler, den ein Neustart nicht behebt"),
                Ending::Retry => {
                    let now = self.now();
                    if !self.restarts.allow(now) {
                        return self.fail("zu viele Neustarts in 10 Minuten");
                    }
                    self.restarts.note(now);
                    self.rec.restarts += 1;
                    self.progress.restarted();
                    self.save();
                    self.log("restart", json!({"restarts": self.rec.restarts}));
                }
            }
        }
    }

    /// Das Konto für einen (Neu-)Start; hat keines Luft, schlafen bis zum nächsten Reset.
    fn choose(&mut self, pinned: Option<String>) -> Result<AccountInfo, String> {
        loop {
            let now = self.now();
            let infos = self.world.ledger.accounts(now);
            if let Some(id) = pinned {
                return infos.into_iter().find(|a| a.id == id && a.signed_in).ok_or(format!("Konto {id} unbekannt oder nicht angemeldet"));
            }
            let choices: Vec<Choice> = infos.iter().map(|a| Choice { id: &a.id, signed_in: a.signed_in, standing: a.standing }).collect();
            let room = |id: &str| model_room(&infos, id, self.spec.model.as_deref());
            if let Some(id) = target_with_models(&choices, None, room, false) {
                let id = id.to_string();
                self.rec.wait_until = None;
                return Ok(infos.into_iter().find(|a| a.id == id).expect("Ziel stammt aus der Liste"));
            }
            let resets: Vec<f64> = infos.iter().flat_map(|a| a.resets.iter().copied()).collect();
            let secs = wait_seconds(&resets, now);
            self.rec.phase = Phase::Waiting;
            self.rec.wait_until = Some(now + secs);
            self.save();
            self.log("waiting", json!({"seconds": secs.round()}));
            self.world.clock.sleep(secs);
        }
    }

    fn point_slot(&mut self, account: &AccountInfo) -> Result<(), String> {
        let slot = self.world.places.slot(&self.spec.name);
        let done = match self.world.links.target(&slot) {
            Some(now) if now == account.dir => Ok(()),
            Some(_) => self.world.links.retarget(&slot, &account.dir),
            None if std::fs::symlink_metadata(&slot).is_ok() => return Err("Am Ort des Slots liegt ein echter Ordner; er bleibt unberührt".into()),
            None => self.world.links.create(&slot, &account.dir),
        };
        done.map_err(|e| format!("Slot-Junction nicht gesetzt: {e}"))?;
        if self.rec.account != account.id {
            self.log("account", json!({"from": self.rec.account, "to": account.id}));
            self.rec.account = account.id.clone();
            (self.last_live, self.left) = (None, None);
        }
        Ok(())
    }

    fn watch(&mut self, proc: &mut dyn ClaudeProc) {
        let mut closed = false;
        loop {
            match proc.next_line(TICK) {
                Line::Closed => return,
                Line::Idle => {}
                Line::Text(line) => {
                    let now = self.now();
                    if let Some(event) = parse(&line, now) {
                        self.on_event(&event, now);
                    }
                }
            }
            let held = self.hold && self.progress.last.is_some() && !self.progress.turn_open;
            if !closed && (self.progress.finished() || held) {
                proc.close_stdin();
                closed = true;
                self.log("close_stdin", json!({}));
            }
            self.between(proc, closed);
        }
    }

    fn on_event(&mut self, event: &Event, now: f64) {
        self.progress.apply(event);
        let kind = event.kind();
        self.rec.last_event = Some(kind.clone());
        self.rec.last_event_at = Some(now);
        match event {
            Event::Init { session_id } => {
                self.rec.session_id = Some(session_id.clone());
                self.log(&kind, json!({}));
            }
            Event::RateLimit(live) => {
                let echo = self.left.is_some_and(|(left, at)| from_left_account(live, &left, at, now));
                let w = |x: Option<deck_core::claude::usage_live::Window>| (x.map(|w| w.percent), x.and_then(|w| w.resets_at));
                let ((five, five_reset), (week, week_reset)) = (w(live.session), w(live.week));
                self.log(&kind, json!({"account": self.rec.account, "five_hour": five, "five_hour_reset": five_reset, "week": week, "week_reset": week_reset, "from_left_account": echo}));
                if !echo {
                    self.world.ledger.write_live(&self.rec.account, *live);
                    self.last_live = Some(*live);
                    self.switch(None);
                }
            }
            Event::Result { is_error, subtype, text } => {
                let _ = write_result(self.world.places, &self.spec.name, text);
                self.log(&kind, json!({"is_error": is_error, "subtype": subtype}));
            }
            Event::Background { running } => self.log(&kind, json!({"running": running})),
            _ if QUIET.contains(&kind.as_str()) => {}
            _ => self.log(&kind, json!({})),
        }
        self.save();
    }

    /// Zwischen zwei Zeilen: Aufträge von `switch` und `send`, Auslastung nachsehen.
    fn between(&mut self, proc: &mut dyn ClaudeProc, closed: bool) {
        if let Some(to) = take_switch_request(self.world.places, &self.spec.name) {
            self.switch(Some(to));
        }
        if !closed
            && !self.hold
            && let Some(text) = take_inbox(self.world.places, &self.spec.name)
            && proc.send(&user_line(&text)).is_ok()
        {
            self.progress.sent();
            self.log("send", json!({}));
        }
        if self.now() - self.checked_at >= CHECK_EVERY_S {
            self.switch(None);
        }
    }

    /// `manual`: `None` = selbsttätig nach den Regeln, `Some(None)` = bestes Konto,
    /// `Some(Some(id))` = dieses Konto.
    fn switch(&mut self, manual: Option<Option<String>>) {
        let now = self.now();
        self.checked_at = now;
        let infos = self.world.ledger.accounts(now);
        let choices: Vec<Choice> = infos.iter().map(|a| Choice { id: &a.id, signed_in: a.signed_in, standing: a.standing }).collect();
        let model = self.spec.model.clone();
        let room = |id: &str| model_room(&infos, id, model.as_deref());
        let to = match &manual {
            None => switch_to_with(&self.rec.account, &choices, self.rec.last_switch_at, now, room),
            Some(None) => target_with_models(&choices, Some(&self.rec.account), room, false),
            Some(Some(id)) => infos.iter().find(|a| &a.id == id && a.signed_in).map(|a| a.id.as_str()),
        };
        let held = manual.is_none() && hold(&self.rec.account, &choices, room);
        if held != self.hold {
            self.hold = held;
            self.log("hold", json!({"account": self.rec.account, "on": held}));
        }
        let Some(info) = to.filter(|t| *t != self.rec.account).and_then(|t| infos.iter().find(|a| a.id == t)) else {
            if manual.is_some() {
                self.log("switch_skipped", json!({"account": self.rec.account}));
            }
            return;
        };
        let slot = self.world.places.slot(&self.spec.name);
        match self.world.links.retarget(&slot, &info.dir) {
            Ok(()) => {
                self.log("switch", json!({"from": self.rec.account, "to": info.id, "manual": manual.is_some()}));
                self.rec.account = info.id.clone();
                self.left = self.last_live.take().map(|l| (l, now));
                self.rec.switches += 1;
                self.rec.last_switch_at = Some(now);
                self.save();
            }
            Err(e) => self.log("switch_failed", json!({"to": info.id, "os_error": e.raw_os_error()})),
        }
    }

    /// Ist das jetzige Konto laut Auslastung fällig?
    fn account_due(&self) -> bool {
        self.world.ledger.accounts(self.now()).iter().any(|a| a.id == self.rec.account && due(&a.standing))
    }

    fn finish(mut self, phase: Phase) -> Phase {
        let slot = self.world.places.slot(&self.spec.name);
        let removed = self.world.links.remove(&slot);
        self.log("end", json!({"phase": phase.name(), "slot_removed": removed.as_ref().is_ok_and(|r| *r)}));
        remove_run_files(self.world.places, &self.spec.name);
        self.rec.phase = phase;
        self.rec.claude = None;
        self.rec.wait_until = None;
        self.rec.ended_at = Some(self.now());
        self.save();
        phase
    }
}

/// Hat das Konto `id` Luft für das Modell des Arbeiters? Ohne `--model` immer.
fn model_room(infos: &[AccountInfo], id: &str, model: Option<&str>) -> bool {
    let Some(model) = model else { return true };
    infos.iter().find(|a| a.id == id).is_none_or(|a| a.models.room_by(|l| deck_core::model_limit::matches_either(model, l)))
}
