//! Der Aufseher eines Arbeiters: Konto wählen, Slot-Junction setzen, claude starten,
//! Ausgabe mitlesen, Zustand schreiben, Konto wechseln, nach Absturz fortsetzen, aufräumen.
//! Die Regeln stehen in `deck_core::worker`; hier ist nur der Ablauf.

use std::io;
use std::time::Duration;

use deck_core::worker::admission::{account, loads, switch_to};
use deck_core::worker::args::{Spec, claude_args, user_line};
use deck_core::worker::event::{Event, parse};
use deck_core::worker::progress::{Ending, Progress};
use deck_core::worker::record::{Phase, Proc, WorkerRecord};
use deck_core::claude::usage_live::Live;
use deck_core::worker::rules::{NEXT_TURN_S, RESUME_PROMPT, Restarts, due, from_left_account, hold};
use serde_json::json;

use super::files::{log_event, remove_run_files, remove_spec, switch_request, take_inbox, write_record, write_result};
use super::places::Places;
use super::seat::{choices, lock};
use super::sys::{AccountInfo, ClaudeProc, Clock, Launcher, Ledger, Line, Links};

const TICK: Duration = Duration::from_secs(1);
/// So oft prüft der Aufseher die Auslastung auch ohne neue Antwort (Poller-Cache).
const CHECK_EVERY_S: f64 = 60.0;
/// Gemessen: claude speichert ein Ergebnis nach 0,14 s und ruft frühestens nach 0,7 s das nächste Werkzeug.
const FLUSH_S: f64 = 0.4;
/// `error` eines Arbeiters, der auf dem Server weiterläuft.
const MOVED: &str = "läuft auf dem Server weiter";
/// Ereignisse, die zu oft kommen, um sie ins Protokoll zu schreiben.
const QUIET: &[&str] =
    &["assistant", "user", "stream_event", "tool_progress", "keep_alive", "system/thinking_tokens", "system/task_progress", "system/task_started",
      "system/task_updated", "system/task_notification", "system/status", "system/vcs_state_changed", "system/hook_started", "system/hook_response"];

pub struct World<'a> {
    pub places: &'a Places,
    pub links: &'a dyn Links,
    pub launcher: &'a dyn Launcher,
    pub ledger: &'a dyn Ledger,
    pub clock: &'a dyn Clock,
    /// Lebt dieser Prozess noch? Ein verwaister Arbeiter belegt keinen Platz.
    pub alive: &'a dyn Fn(Proc) -> bool,
    /// Diesen Prozess samt Kindern beenden.
    pub kill: &'a dyn Fn(Proc) -> io::Result<()>,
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
        session_id: spec.resume.clone(),
        after: spec.after.clone(),
        priority: spec.priority,
        owner: spec.owner.clone(),
        started_at: now,
        updated_at: now,
        result_file: world.places.result(&spec.name).to_string_lossy().into_owned(),
        ..WorkerRecord::default()
    };
    let progress = Progress { session_id: spec.resume.clone(), ..Progress::default() };
    let mut sv = Supervisor { world, spec, rec, progress, restarts: Restarts::default(), checked_at: now, last_live: None, left: None, hold: false, cut: false, result_at: now, unsaved: false, logged_live: None };
    sv.save();
    let phase = sv.run();
    sv.finish(phase)
}

pub(super) struct Supervisor<'a> {
    pub(super) world: &'a World<'a>,
    pub(super) spec: &'a Spec,
    pub(super) rec: WorkerRecord,
    pub(super) progress: Progress,
    restarts: Restarts,
    checked_at: f64,
    /// Letzter Stand des jetzigen Kontos aus einer Antwort.
    pub(super) last_live: Option<Live>,
    /// Letzter Stand des verlassenen Kontos und wann es verlassen wurde.
    pub(super) left: Option<(Live, f64)>,
    /// Fällig ohne Ziel: keine neue Runde, nach der Antwort auf den Reset warten.
    hold: bool,
    /// claude wurde zum Stillhalten beendet, nicht abgestürzt.
    cut: bool,
    /// Wann das letzte Ergebnis kam.
    result_at: f64,
    /// Der Zustand ließ sich zuletzt nicht speichern; gemeldet wird nur der Wechsel.
    unsaved: bool,
    /// Konto und Prozente der letzten `rate_limit`-Zeile im Protokoll.
    logged_live: Option<(String, Option<i64>, Option<i64>)>,
}

impl Supervisor<'_> {
    pub(super) fn now(&self) -> f64 {
        self.world.clock.now()
    }

    pub(super) fn save(&mut self) {
        self.rec.updated_at = self.now();
        let done = write_record(self.world.places, &self.rec);
        if done.is_err() != std::mem::replace(&mut self.unsaved, done.is_err()) {
            self.log("record_saved", json!({"ok": done.is_ok(), "os_error": done.err().and_then(|e| e.raw_os_error())}));
        }
    }

    pub(super) fn log(&self, kind: &str, fields: serde_json::Value) {
        log_event(self.world.places, &self.spec.name, self.now(), kind, fields);
    }

    fn fail(&mut self, why: &str) -> Phase {
        self.rec.error = Some(why.to_string());
        Phase::Failed
    }

    fn run(&mut self) -> Phase {
        // Nur für den ersten Start: fortgesetzt führte der alte Wunsch an allen Grenzen vorbei.
        let mut pinned = self.spec.account.clone().filter(|_| self.spec.resume.is_none());
        let mut news = self.spec.news.clone();
        // Eine Nachricht, die erst ankam, als claude schon am Ende war.
        let mut late: Option<String> = None;
        loop {
            let account = match self.choose(&mut pinned) {
                Ok(Some(a)) => a,
                Ok(None) => {
                    self.rec.error = Some(MOVED.into());
                    return Phase::Stopped;
                }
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
            let message = match &late {
                Some(text) => text.as_str(),
                None if resume.is_some() => RESUME_PROMPT,
                None => self.spec.prompt.as_str(),
            };
            let message = news.as_ref().map_or_else(|| message.to_string(), |n| format!("{n}\n\n{message}"));
            if proc.send(&user_line(&message)).is_ok() {
                (news, late) = (None, None);
                self.progress.sent();
                self.watch(proc.as_mut());
            }
            let code = proc.wait_exit();
            self.rec.claude = None;
            self.rec.exit_code = code;
            self.log("exit", json!({"code": code, "reason": proc.exit_reason()}));
            self.hold = false;
            let cut = std::mem::take(&mut self.cut);
            match self.progress.ending_on(self.account_due()) {
                Ending::Done => match take_inbox(self.world.places, &self.spec.name) {
                    Some(text) => {
                        self.log("late_message", json!({}));
                        late = Some(text);
                        self.progress.restarted();
                    }
                    None => return Phase::Done,
                },
                Ending::Failed => return self.fail("claude meldet einen Fehler, den ein Neustart nicht behebt"),
                Ending::Retry if cut => self.progress.restarted(),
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

    fn point_slot(&mut self, account: &AccountInfo) -> Result<(), String> {
        let slot = self.world.places.slot(&self.spec.name);
        let done = match self.world.links.target(&slot) {
            Some(now) if now == account.dir => Ok(()),
            Some(_) => self.world.links.retarget(&slot, &account.dir),
            None if std::fs::symlink_metadata(&slot).is_ok() => return Err("Am Ort des Slots liegt ein echter Ordner; er bleibt unberührt".into()),
            None => self.world.links.create(&slot, &account.dir),
        };
        done.map_err(|e| format!("Slot nicht gesetzt: {e}"))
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
            if self.progress.may_follow && !self.progress.turn_open && self.now() - self.result_at >= NEXT_TURN_S {
                self.progress.none_followed();
            }
            let held = self.hold && self.progress.last.is_some() && !self.progress.turn_open;
            if !closed && (self.progress.finished() || held) {
                proc.close_stdin();
                closed = true;
                self.log("close_stdin", json!({}));
            }
            self.between(proc, closed);
            if !closed && self.should_cut() && self.cut(proc) {
                return;
            }
        }
    }

    fn on_event(&mut self, event: &Event, now: f64) {
        self.progress.apply(event);
        let kind = event.kind();
        self.rec.last_event = Some(kind.clone());
        self.rec.last_event_at = Some(now);
        match event {
            Event::Assistant { doing: Some(doing), .. } => self.rec.doing = Some(doing.clone()),
            Event::Init { session_id } => {
                self.rec.session_id = Some(session_id.clone());
                self.log(&kind, json!({}));
            }
            Event::RateLimit(live) => {
                let echo = self.left.is_some_and(|(left, at)| from_left_account(live, &left, at, now));
                let w = |x: Option<deck_core::claude::usage_live::Window>| (x.map(|w| w.percent), x.and_then(|w| w.resets_at));
                let ((five, five_reset), (week, week_reset)) = (w(live.session), w(live.week));
                let shown = (self.rec.account.clone(), five, week);
                if self.logged_live.as_ref() != Some(&shown) {
                    self.log(&kind, json!({"account": self.rec.account, "five_hour": five, "five_hour_reset": five_reset, "week": week, "week_reset": week_reset, "from_left_account": echo}));
                    self.logged_live = Some(shown);
                }
                if !echo {
                    self.world.ledger.write_live(&self.rec.account, *live);
                    self.last_live = Some(*live);
                    self.switch(None);
                }
            }
            Event::Result { is_error, subtype, text } => {
                self.result_at = now;
                let saved = write_result(self.world.places, &self.spec.name, text);
                self.log(&kind, json!({"is_error": is_error, "subtype": subtype, "saved": saved.is_ok()}));
            }
            Event::Background { running } => self.log(&kind, json!({"running": running})),
            _ if QUIET.contains(&kind.as_str()) => {}
            _ => self.log(&kind, json!({})),
        }
        self.save();
    }

    /// Zum Stillhalten beenden. claude schreibt das letzte Ergebnis noch in den Verlauf.
    fn cut(&mut self, proc: &mut dyn ClaudeProc) -> bool {
        self.world.clock.sleep(FLUSH_S);
        let killed = (self.world.kill)(proc.proc()).is_ok();
        self.log("park", json!({"at_rest": self.progress.at_rest(), "killed": killed}));
        self.cut = killed;
        killed
    }

    /// Zwischen zwei Zeilen: Aufträge von `switch` und `send`, Auslastung nachsehen.
    fn between(&mut self, proc: &mut dyn ClaudeProc, closed: bool) {
        if let Some(to) = switch_request(self.world.places, &self.spec.name) {
            self.switch(Some(to));
            let _ = std::fs::remove_file(self.world.places.switch_request(&self.spec.name));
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
        let limits = self.world.ledger.limits();
        let choices = choices(&infos);
        let model = self.spec.model.clone();
        let room = |id: &str| model_room(&infos, id, model.as_deref());
        // Bis `rec.account` geschrieben ist: sonst wählten alle, die zugleich fällig sind, dasselbe Konto.
        let _lock = lock(self.world.places);
        let loads = loads(&self.rec.name, &self.peers());
        let to = match &manual {
            None => switch_to(&self.rec.account, &choices, self.rec.last_switch_at, now, &loads, &limits, room),
            Some(None) => account(&choices, Some(&self.rec.account), &loads, &limits, room),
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
        if phase == Phase::Done {
            remove_spec(self.world.places, &self.spec.name);
        }
        self.rec.phase = phase;
        (self.rec.claude, self.rec.doing) = (None, None);
        (self.rec.wait_until, self.rec.queued_for) = (None, None);
        self.rec.ended_at = Some(self.now());
        self.save();
        phase
    }
}

/// Hat das Konto `id` Luft für das Modell des Arbeiters? Ohne `--model` immer.
pub(super) fn model_room(infos: &[AccountInfo], id: &str, model: Option<&str>) -> bool {
    let Some(model) = model else { return true };
    infos.iter().find(|a| a.id == id).is_none_or(|a| a.models.room_by(|l| deck_core::model_limit::matches_either(model, l)))
}
