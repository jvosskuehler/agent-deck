//! Einen Agenten im selben Slot neu öffnen (Kontowechsel, `account_moves.rs`) und das
//! Anmeldefenster eines Kontos.
//!
//! Der Neustart ist ein Schließen und Öffnen in einem Zug, unter einem Vorhang: die Shell
//! samt claude endet, das Fenster geht an derselben Stelle neu auf (mit `--resume` setzt
//! claude dort die Session fort), die Nachbarn bleiben liegen. Drei Dinge unterscheiden
//! ihn von „schließen und neu anlegen“:
//!
//! * **Kein Absturz.** Der Tod der alten Shell gilt als vom Deck gewollt, solange der
//!   Slot in [`Restarts`] steht (`alive_slots`), auch wenn `closing` schon verbraucht ist.
//! * **Kein Loch im Raster.** So lange zählt der Slot für das Kacheln als vorhanden, sonst
//!   rückten die Nachbarn in der Lücke zusammen, und der neue landete am Ende.
//! * **Der Name bleibt vergeben** (`taken`), auch in der Sekunde ohne Shell.
//!
//! Zwei Unterbrechungen fängt er ab. Wird der Agent mittendrin geschlossen, startet der
//! Arbeiter kein neues Fenster mehr, und eine schon gestartete Shell wird beendet, sobald
//! sie sich meldet. Endet das Deck mittendrin, liegt die Marke `<slot>.restart` noch da:
//! das nächste Deck meldet den Agenten als unterbrochen statt als beim Start tot, und
//! `crash_resume` öffnet ihn unter dem Zielkonto wieder.
//!
//! Das Deck fragt mit [`WtHost::restart_state`] nach und räumt mit
//! [`WtHost::finish_restart`] ab.

use super::*;

/// So lange wartet der Neustart, bis das alte Fenster zu ist. Vorher darf das neue nicht
/// starten: `wt -w deck-<Slot>` hinge sonst einen Tab an das sterbende Fenster.
const GONE_WAIT: Duration = Duration::from_secs(5);
/// Nach dieser Zeit (s) gilt ein nie abgeräumter Neustart als vorbei.
const FORGET_AFTER_S: f64 = 600.0;
/// So lange (s) kann die Shell eines mitten im Neustart geschlossenen Agenten noch kommen.
const DROPPED_WAIT_S: f64 = 60.0;
/// So lange (s) sucht das Deck nach einem eben geöffneten Anmeldefenster.
const LOGIN_FRONT_S: f64 = 15.0;

/// Stand eines Neustarts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Restart {
    /// Für diesen Slot läuft keiner.
    None,
    /// Die neue Shell hat sich noch nicht gemeldet.
    Running,
    /// Die neue Shell lebt.
    Done,
    /// Die alte Shell ließ sich nicht beenden: nichts wurde gestartet.
    Failed,
}

pub(super) struct Entry {
    /// Die Shell, die beendet wurde: eine andere PID im Slot ist die neue.
    old_pid: u32,
    since: f64,
    failed: Arc<AtomicBool>,
    /// Der Agent wurde mittendrin geschlossen: kein neues Fenster mehr starten.
    dropped: Arc<AtomicBool>,
    /// Liegt er gerade in der Ablage? Folgt ihr bis zum Verstecken ([`follow_parking`]).
    parked: Arc<AtomicBool>,
    /// Reihenfolge des Blocks beim Beginn: gilt für jeden Neustart, der währenddessen im
    /// selben Block dazukommt (`arrange::order_in_restart`).
    order: Vec<String>,
    /// Gerade öffnet der zweite Versuch: nur ihm steht der Name des Slots zu.
    pub(super) again: bool,
}

pub(super) type Restarts = HashMap<String, Entry>;

/// Den Ablage-Stand in die laufenden Neustarts übernehmen: wer währenddessen zurückgeholt
/// oder weggelegt wird, dessen neues Fenster bleibt sichtbar bzw. wird versteckt.
pub(super) fn follow_parking(restarts: &Restarts, parked: &BTreeSet<String>) {
    for (slot, e) in restarts {
        e.parked.store(parked.contains(slot), Ordering::SeqCst);
    }
}

/// So oft (je 15 ms) sieht das Deck nach dem Verstecken noch nach: Windows Terminal zeigt
/// ein neues Fenster beim Aufgehen mehr als einmal und holte es sonst wieder hervor.
const STAY_HIDDEN_CHECKS: u32 = 100;

/// Das neue Fenster eines geparkten Agenten gleich wieder verstecken und den Fokus dem
/// Fenster zurückgeben, das ihn vorher hatte: Windows Terminal zeigt jedes neue Fenster.
/// `still_parked` wird bei jedem Verstecken gefragt: inzwischen zurückgeholt, bleibt es zu sehen.
pub(super) fn hide_when_open(d: &dyn Desktop, slot: &str, front: Option<deck_win::Hwnd>, pause: &dyn Fn(Duration), still_parked: &dyn Fn() -> bool) {
    let until = Instant::now() + OPEN_WAIT;
    while Instant::now() < until {
        if let Some(h) = wt_tiles::hwnd_of(d, slot) {
            if !still_parked() {
                note(format!("Agent {slot}: inzwischen aus der Ablage geholt, neues Fenster bleibt sichtbar"));
                return;
            }
            hide(d, h, front);
            let mut again = 0;
            for _ in 0..STAY_HIDDEN_CHECKS {
                pause(Duration::from_millis(15));
                if let Some(h) = wt_tiles::hwnd_of(d, slot).filter(|_| still_parked()) {
                    hide(d, h, front);
                    again += 1;
                }
            }
            if again > 0 {
                note(format!("Agent {slot}: Windows Terminal zeigte das neue Fenster noch {again}-mal, wieder versteckt"));
            }
            return;
        }
        pause(Duration::from_millis(15));
    }
    note(format!("Agent {slot}: neues Fenster nach dem Umzug nicht gefunden, bleibt in der Ablage"));
}

fn hide(d: &dyn Desktop, h: deck_win::Hwnd, front: Option<deck_win::Hwnd>) {
    let _ = d.set_visible(h, false);
    let _ = front.map(|f| d.focus(f));
}

impl WtHost {
    /// Den Agenten `slot` beenden und im selben Fenster-Platz neu öffnen: im Ordner `cwd`
    /// (falls es ihn gibt, sonst im Ordner des Blocks), mit der Flag-Zeile `args`, unter
    /// dem Konto `account`; `old_account` ist das, unter dem er bisher lief. `false` = nicht
    /// begonnen (Slot lebt nicht, Block fehlt, Flags unbrauchbar, oder es läuft schon einer).
    pub fn restart_agent(&mut self, slot: &str, cwd: Option<&str>, args: &str, prompt: Option<&str>, account: Option<&LaunchAccount>, old_account: &str) -> bool {
        let win: String = slot.chars().take(1).collect();
        let Some(block) = self.folder(&win) else { return false };
        let Some(pid) = self.alive_slots().get(slot).copied() else { return false };
        let created = self.shells.get(slot).map(|s| s.1);
        // Ein Agent, den das Deck gerade schließt, lebt noch einen Moment: ihn jetzt neu zu
        // öffnen, brächte ihn nach dem Schließen zurück.
        if self.restarts.contains_key(slot) || self.closing.contains(slot) {
            return false;
        }
        let argv = match wt::claude_argv(None, Some(args)) {
            Ok(a) => a.into_iter().chain(prompt.map(String::from)).collect::<Vec<_>>(),
            Err(e) => {
                note(format!("wt_host.restart {slot}: Argumente unbrauchbar ({e})"));
                return false;
            }
        };
        let folder = self.reopen_folder(self.env_of(slot), cwd).unwrap_or(block);
        // Der Block in seiner jetzigen Reihenfolge: der neue bekommt den Platz des alten.
        let lying: Vec<String> = self.screen_rows(&win).0.concat();
        let in_block = |s: &&String| s.chars().take(1).collect::<String>() == win;
        let restarting: Vec<String> = self.restarts.keys().filter(in_block).cloned().collect();
        let oldest = self.restarts.iter().filter(|(s, _)| in_block(s)).min_by(|a, b| a.1.since.total_cmp(&b.1.since));
        let before = oldest.map(|(_, e)| e.order.clone()).unwrap_or_default();
        let mut order = deck_core::arrange::order_in_restart(&before, &lying, &self.terminals(&win), &restarting);
        order.retain(|s| !self.parked.contains(s));
        // Ein geparktes Fenster ist versteckt: nur `find_window` sieht es, und das neue soll
        // es auch bleiben.
        let parked = self.parked.contains(slot);
        let d = self.fx.desktop.clone();
        let find = move |d: &dyn Desktop, slot: &str| if parked { d.find_window(wt::WINDOW_CLASS, slot) } else { wt_tiles::hwnd_of(d, slot) };
        let old = find(d.as_ref(), slot);
        let around = old.and_then(|h| d.window_rect(h));
        let spot = old.filter(|h| !d.is_minimized(*h)).and_then(|h| {
            let r = d.frame_rect(h)?;
            Some(wt::spot((i64::from(r.left), i64::from(r.top), i64::from(r.width()), i64::from(r.height())), d.scale_of(h), self.cell))
        });
        let line = self.window_line(self.env_of(slot), slot, &folder, &argv, spot.as_ref(), account);
        note(format!("Agent {slot}: wird neu geöffnet (pid {pid})"));
        let (failed, dropped) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        let parked_now = Arc::new(AtomicBool::new(parked));
        let entry = Entry { old_pid: pid, since: (self.clock)(), failed: failed.clone(), dropped: dropped.clone(), parked: parked_now.clone(), order: order.clone(), again: false };
        self.restarts.insert(slot.to_string(), entry);
        self.closing.insert(slot.to_string());
        let path = self.setup.state_dir.join(format!("{slot}{}", wt::PID_SUFFIX));
        let marker = self.restart_marker(slot);
        let old_account = old_account.to_string();
        let mark = move |launched: bool| {
            let v = serde_json::json!({ "launched": launched, "old_pid": pid, "old_account": old_account });
            if let Err(e) = save_json(&marker, &v) {
                note(format!("wt_host.restart: Marke nicht geschrieben ({e})"));
            }
        };
        mark(false);
        let (p, launcher, hold) = (self.fx.procs.clone(), self.fx.launcher.clone(), self.frame_hold.clone());
        let slot = slot.to_string();
        self.worker.run(move || {
            let d = d.as_ref();
            let front = d.foreground().map(|w| w.hwnd).filter(|h| Some(*h) != old);
            under_curtain(d, around, &hold, |wait| {
                if let Err(e) = p.kill_tree(pid) {
                    // taskkill /T meldet einen Fehler, wenn ein Unterprozess bleibt, auch wenn Shell und claude schon weg sind.
                    let shell_lives = created.is_none_or(|c| p.process_start(pid).is_some_and(|s| wt::same_start(s as i64, c)));
                    if shell_lives {
                        note(format!("wt_host.restart pid={pid}: {e}"));
                        failed.store(true, Ordering::SeqCst);
                        return;
                    }
                    note(format!("Agent {slot}: Shell beendet, aber nicht jeder Unterprozess ({e}), Neustart geht weiter"));
                }
                let _ = fs::remove_file(&path);
                let pause = |t: Duration| match wait {
                    Some(w) => w(t),
                    None => std::thread::sleep(t),
                };
                let until = Instant::now() + GONE_WAIT;
                while old.is_some() && find(d, &slot) == old && Instant::now() < until {
                    pause(Duration::from_millis(30));
                }
                if dropped.load(Ordering::SeqCst) {
                    return;
                }
                if !launcher.launch(&line) {
                    note(format!("Agent {slot}: neues Fenster nicht gestartet"));
                    return;
                }
                if !dropped.load(Ordering::SeqCst) {
                    mark(true);
                }
                if parked_now.load(Ordering::SeqCst) {
                    hide_when_open(d, &slot, front, &pause, &|| parked_now.load(Ordering::SeqCst));
                    return;
                }
                let Some(wait) = wait else { return };
                let until = Instant::now() + OPEN_WAIT;
                while wt_tiles::hwnd_of(d, &slot).is_none() && Instant::now() < until {
                    wait(Duration::from_millis(40));
                }
                place_until_still(d, &order, wait, OPEN_ROUNDS);
            });
        });
        self.alive_ts = -1.0;
        true
    }

    /// Das neue Fenster kam nie: noch einmal öffnen, im selben Slot. `false` = nicht gestartet.
    pub fn retry_restart(&mut self, slot: &str, cwd: Option<&str>, args: &str, prompt: Option<&str>, account: Option<&LaunchAccount>) -> bool {
        let win: String = slot.chars().take(1).collect();
        let again = |r: &mut Restarts, on: bool| r.get_mut(slot).into_iter().for_each(|e| e.again = on);
        again(&mut self.restarts, true);
        let opened = self.resume_agent(self.env_of(slot), &win, slot, cwd, args, prompt, account);
        again(&mut self.restarts, false);
        opened.is_some()
    }

    /// Schließt das Deck diesen Agenten gerade (seine Shell lebt noch einen Moment)?
    pub fn is_closing(&self, slot: &str) -> bool {
        self.closing.contains(slot)
    }

    /// Wie steht der Neustart von `slot`?
    pub fn restart_state(&mut self, slot: &str) -> Restart {
        let Some((old, failed)) = self.restarts.get(slot).map(|e| (e.old_pid, e.failed.load(Ordering::SeqCst))) else {
            return Restart::None;
        };
        if failed {
            return Restart::Failed;
        }
        match self.alive_slots().get(slot) {
            Some(pid) if *pid != old => Restart::Done,
            _ => Restart::Running,
        }
    }

    /// Läuft in der Shell von `slot` ein Programm (claude)? `None` = nicht zu sagen (Slot
    /// lebt nicht, Prozessliste nicht lesbar).
    pub fn shell_has_child(&mut self, slot: &str) -> Option<bool> {
        let pid = self.alive_slots().get(slot).copied()?;
        Some(self.fx.procs.list()?.iter().any(|p| p.parent_pid == pid))
    }

    /// Den Neustart abhaken (fertig, gescheitert oder aufgegeben).
    pub fn finish_restart(&mut self, slot: &str) {
        if self.restarts.remove(slot).is_some() {
            let _ = fs::remove_file(self.restart_marker(slot));
            self.closing.remove(slot);
            self.alive_ts = -1.0;
        }
    }

    fn restart_marker(&self, slot: &str) -> std::path::PathBuf {
        self.setup.state_dir.join(format!("{slot}{}", wt::RESTART_SUFFIX))
    }

    /// Neustarts eines früheren Decks, die nie begannen: (Slot, Konto der alten Shell).
    pub fn drain_undone_restarts(&mut self) -> Vec<(String, String)> {
        self.alive_slots();
        std::mem::take(&mut self.undone_restarts)
    }

    /// Aus [`WtHost::close_agent`]: den Agenten mitten im Neustart schließen. `false` = es
    /// läuft keiner, oder die neue Shell lebt schon (die schließt `close_agent` wie jede).
    pub(super) fn drop_restart(&mut self, slot: &str) -> bool {
        let Some(old) = self.restarts.get(slot).map(|e| e.old_pid) else { return false };
        if self.alive_slots().get(slot).is_some_and(|p| *p != old) {
            return false;
        }
        let Some(entry) = self.restarts.remove(slot) else { return false };
        entry.dropped.store(true, Ordering::SeqCst);
        let _ = fs::remove_file(self.restart_marker(slot));
        self.closing.insert(slot.to_string());
        self.dropped_restarts.insert(slot.to_string(), (self.clock)() + DROPPED_WAIT_S);
        note(format!("Agent {slot}: mitten im Neustart geschlossen, kein neues Fenster"));
        self.alive_ts = -1.0;
        true
    }

    /// Aus [`WtHost::alive_slots`]: die verspätete Shell eines mitten im Neustart
    /// geschlossenen Agenten aus `out` nehmen und beenden.
    pub(super) fn reap_dropped_restarts(&mut self, out: &mut BTreeMap<String, u32>, started: &mut BTreeMap<String, f64>, now: f64) {
        self.dropped_restarts.retain(|_, until| *until > now);
        let late: Vec<(String, u32)> = self.dropped_restarts.keys().filter_map(|s| out.get(s).map(|p| (s.clone(), *p))).collect();
        for (slot, pid) in late {
            out.remove(&slot);
            started.remove(&slot);
            self.dropped_restarts.remove(&slot);
            self.closing.insert(slot.clone());
            note(format!("Agent {slot}: Shell kam nach dem Schließen, wird beendet"));
            let (p, path) = (self.fx.procs.clone(), self.setup.state_dir.join(format!("{slot}{}", wt::PID_SUFFIX)));
            self.worker.run(move || match p.kill_tree(pid) {
                Ok(()) => {
                    let _ = fs::remove_file(&path);
                }
                Err(e) => note(format!("wt_host.restart pid={pid}: nicht beendet ({e})")),
            });
        }
    }

    /// Beim ersten Blick nach dem Start: Neustarts, die ein früheres Deck nicht zu Ende
    /// brachte. Lebt noch die alte Shell, fand er nie statt ([`Self::drain_undone_restarts`]);
    /// lebt die neue, ist er fertig; sonst wird der Slot als unterbrochen gemeldet.
    pub(super) fn find_cut_restarts(&mut self, out: &BTreeMap<String, u32>) {
        let names = fs::read_dir(&self.setup.state_dir)
            .map(|rd| rd.flatten().filter_map(|e| e.file_name().into_string().ok()).collect::<Vec<_>>())
            .unwrap_or_default();
        for slot in names.iter().filter_map(|n| n.strip_suffix(wt::RESTART_SUFFIX)) {
            let path = self.restart_marker(slot);
            let v = load_json(&path).unwrap_or_default();
            let launched = v.get("launched").and_then(Value::as_bool).unwrap_or(false);
            let _ = fs::remove_file(&path);
            if let Some(pid) = out.get(slot) {
                let old_pid = v.get("old_pid").and_then(Value::as_u64);
                if let (Some(old_account), true) = (v.get("old_account").and_then(Value::as_str), old_pid == Some(u64::from(*pid))) {
                    note(format!("Agent {slot}: Neustart beim Ende des letzten Decks nie begonnen, läuft weiter unter {old_account}"));
                    self.undone_restarts.push((slot.to_string(), old_account.to_string()));
                }
                continue;
            }
            note(format!("Agent {slot}: Neustart beim Ende des letzten Decks unterbrochen"));
            let cut = Some(deck_core::crash_resume::RestartCut { launched });
            match self.ended.iter_mut().find(|e| e.slot == slot) {
                Some(e) => e.restart_cut = cut,
                None => self.ended.push(Ended { slot: slot.to_string(), by_deck: false, at_start: true, restart_cut: cut }),
            }
        }
    }

    /// Die Ablage hat sich geändert (`WtHost::set_parked`): laufende Neustarts folgen ihr.
    pub fn follow_parking(&mut self) {
        follow_parking(&self.restarts, &self.parked);
    }

    /// Startet das Deck diesen Agenten gerade neu? Seine Shell fehlt dann einen Moment.
    pub fn is_restarting(&self, slot: &str) -> bool {
        self.restarts.contains_key(slot)
    }

    /// Slots im Neustart, für das Kacheln und die Namensvergabe; Vergessenes fällt heraus.
    pub(super) fn restarting(&mut self, now: f64) -> Vec<String> {
        let state_dir = &self.setup.state_dir;
        self.restarts.retain(|slot, e| {
            let keep = now - e.since < FORGET_AFTER_S;
            if !keep {
                let _ = fs::remove_file(state_dir.join(format!("{slot}{}", wt::RESTART_SUFFIX)));
            }
            keep
        });
        self.restarts.keys().cloned().collect()
    }

    /// Das Anmeldefenster eines Kontos öffnen: ein eigenes, sichtbares Fenster von Windows
    /// Terminal, in dem `claude auth login` läuft (`resources/wt_login.ps1`). `config_dir`
    /// ist der Ordner des Kontos, `None` = Hauptkonto.
    pub fn launch_login(&mut self, id: &str, config_dir: Option<&str>, label: &str, english: bool) {
        let s = &self.setup;
        let script = s.script.with_file_name(crate::app_paths::WT_LOGIN_FILE);
        let spec = deck_core::wt_spec::login_spec(config_dir, label, english);
        let cwd = deck_core::paths::home_dir().to_string_lossy().into_owned();
        let line = deck_core::wt_spec::login_argv(&s.wt_exe, &s.shell, &script.to_string_lossy(), &spec, id, &cwd);
        self.front_once(deck_core::wt_spec::login_title(id));
        let (launcher, id) = (self.fx.launcher.clone(), id.to_string());
        self.worker.run(move || {
            if !launcher.launch(&line) {
                note(format!("Konto {id}: Anmeldefenster nicht gestartet"));
            }
        });
    }

    /// Ein eben gestartetes Terminal-Fenster mit diesem Titel nach vorn holen, sobald es da ist.
    pub fn front_once(&mut self, title: String) {
        self.login_fronts.retain(|(t, _)| *t != title);
        self.login_fronts.push((title, (self.clock)() + LOGIN_FRONT_S));
    }

    /// Je Takt: ein eben geöffnetes Anmeldefenster nach vorn holen, sobald es da ist.
    /// Windows Terminal läuft schon (die Agenten) und darf kurz nach einem Klick im Deck
    /// kein Fenster selbst aktivieren: es läge hinter allen anderen, nur die Taskleiste
    /// blinkte, und der Browser der Anmeldung ginge ebenso hinten auf.
    pub fn front_login_windows(&mut self) {
        if self.login_fronts.is_empty() {
            return;
        }
        let now = (self.clock)();
        let d = self.fx.desktop.clone();
        let mut found = Vec::new();
        self.login_fronts.retain(|(title, until)| match d.find_window(wt::WINDOW_CLASS, title) {
            Some(h) => {
                found.push(h);
                false
            }
            None => now < *until,
        });
        for h in found {
            let d = d.clone();
            self.worker.run(move || {
                let _ = d.focus(h);
            });
        }
    }
}

#[cfg(test)]
#[path = "wt_restart_tests.rs"]
mod tests;
