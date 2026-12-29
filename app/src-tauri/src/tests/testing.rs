//! Attrappen für die Tests der App: ein Desktop, Prozesse, Konsole und Starter. Sie
//! merken sich, was die Logik tun wollte; nichts davon
//! erreicht das echte System. Zusätzlich sperrt jeder Test `forbid_effects()`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use deck_win::arrange::ClassWindow;
use deck_win::console_input::Step;
use deck_win::effects::{ConsoleInput, Desktop, Processes};
use deck_win::focus::Corners;
use deck_win::monitor::Monitor;
use deck_win::taskbar::TaskbarGroup;
use deck_win::procs::ProcessInfo;
use deck_win::{Hwnd, Rect, Result, WindowInfo};

use deck_core::claude::session_copy::Owner;
use deck_services::account_dirs::{AccountDirs, LinkReport, SignIn};
use deck_services::background::{BackgroundChats, Done, Job};

use crate::wt_setup::Launcher;

#[derive(Default)]
struct Desk {
    wt: Vec<(ClassWindow, Rect)>,
    titles: Vec<(Hwnd, String)>,
    fg: Option<WindowInfo>,
    placed: Vec<(Hwnd, Rect)>,
    focused: Vec<Hwnd>,
    corners: Vec<Hwnd>,
    borders: Vec<(Hwnd, u32)>,
    grouped: Vec<(Hwnd, String)>,
    light: Option<bool>,
    restored: Vec<Hwnd>,
    minimized: Vec<Hwnd>,
    raised: Vec<Hwnd>,
    shadows: Vec<(Hwnd, bool)>,
    /// Fenster, die gerade maximiert sind.
    maximized: Vec<Hwnd>,
    /// Fenster von oben nach unten.
    z: Vec<Hwnd>,
    monitors: Vec<Monitor>,
    idle_s: f64,
    /// Versteckte Fenster (Reserve-Agent), wie `wt`, nur unsichtbar.
    hidden: Vec<(ClassWindow, Rect)>,
    /// Jedes `set_visible` in Reihenfolge.
    visibility: Vec<(Hwnd, bool)>,
    /// Beim Verstecken „tippt“ jemand: die Eingabe ist dann gerade eben gewesen.
    type_on_hide: bool,
    /// Gibt es einen Vorhang ([`FakeDesktop::use_curtain`]), und wie oft wurde er gezogen?
    curtain: bool,
    curtains: usize,
}

#[derive(Default)]
pub struct FakeDesktop(Mutex<Desk>);

impl FakeDesktop {
    pub fn add_wt(&self, hwnd: Hwnd, title: &str, rect: Rect, minimized: bool) {
        self.0.lock().unwrap().wt.push((ClassWindow { hwnd, title: title.into(), minimized }, rect));
    }
    /// Ein fremdes Fenster (kein Agent), das lebt: etwa das, aus dem man kam.
    pub fn add_title(&self, hwnd: Hwnd, title: &str) {
        self.0.lock().unwrap().titles.push((hwnd, title.into()));
    }
    pub fn set_foreground(&self, hwnd: Hwnd, title: &str, class: &str) {
        let mut d = self.0.lock().unwrap();
        d.fg = Some(WindowInfo { hwnd, title: title.into(), class: class.into(), pid: 1 });
        // Wer aktiv wird, liegt obenauf.
        d.z.retain(|h| *h != hwnd);
        d.z.insert(0, hwnd);
    }
    /// Ein Fenster des Decks selbst wird aktiv.
    pub fn set_foreground_own(&self, hwnd: Hwnd, title: &str) {
        self.set_foreground(hwnd, title, "Tauri Window");
        if let Some(fg) = self.0.lock().unwrap().fg.as_mut() {
            fg.pid = std::process::id();
        }
    }
    /// Sekunden seit der letzten Eingabe (ohne Aufruf 0: gerade getippt).
    pub fn set_input_idle(&self, secs: f64) {
        self.0.lock().unwrap().idle_s = secs;
    }
    /// Ein anderes Programm zeigt ein verstecktes Fenster wieder (nicht in `visibility`).
    pub fn show_by_other(&self, hwnd: Hwnd) {
        let mut g = self.0.lock().unwrap();
        let d = &mut *g;
        if let Some(i) = d.hidden.iter().position(|(w, _)| w.hwnd == hwnd) {
            d.wt.push(d.hidden.remove(i));
        }
    }
    /// Jedes Verstecken (`false`) und Zeigen (`true`), in Reihenfolge.
    pub fn visibility(&self) -> Vec<(Hwnd, bool)> {
        self.0.lock().unwrap().visibility.clone()
    }
    /// Während das Deck ein Fenster versteckt, wird getippt (Eingabe vor 0 s).
    pub fn type_while_hiding(&self) {
        self.0.lock().unwrap().type_on_hide = true;
    }
    /// Ab jetzt gibt es einen Vorhang (ohne Wirkung, gezählt).
    pub fn use_curtain(&self) {
        self.0.lock().unwrap().curtain = true;
    }
    pub fn curtains(&self) -> usize {
        self.0.lock().unwrap().curtains
    }
    pub fn placed(&self) -> Vec<(Hwnd, Rect)> {
        self.0.lock().unwrap().placed.clone()
    }
    pub fn focused(&self) -> Vec<Hwnd> {
        self.0.lock().unwrap().focused.clone()
    }
    pub fn cornered(&self) -> Vec<Hwnd> {
        self.0.lock().unwrap().corners.clone()
    }
    pub fn bordered(&self) -> Vec<(Hwnd, u32)> {
        self.0.lock().unwrap().borders.clone()
    }
    /// Fenster, die in eine Taskleisten-Gruppe gestellt wurden, mit deren Kennung.
    pub fn grouped(&self) -> Vec<(Hwnd, String)> {
        self.0.lock().unwrap().grouped.clone()
    }
    /// Ein Agentenfenster ist zugegangen.
    pub fn remove_wt(&self, hwnd: Hwnd) {
        self.0.lock().unwrap().wt.retain(|(w, _)| w.hwnd != hwnd);
    }
    pub fn set_light(&self, light: Option<bool>) {
        self.0.lock().unwrap().light = light;
    }
    pub fn restored(&self) -> Vec<Hwnd> {
        self.0.lock().unwrap().restored.clone()
    }
    /// Fenster, die ohne Tastatur nach oben gelegt wurden, in dieser Reihenfolge.
    pub fn raised(&self) -> Vec<Hwnd> {
        self.0.lock().unwrap().raised.clone()
    }
    /// Bei welchen Fenstern der Schatten ab- (`false`) oder angestellt wurde.
    pub fn shadows(&self) -> Vec<(Hwnd, bool)> {
        self.0.lock().unwrap().shadows.clone()
    }
    /// Ein Agentenfenster wurde verschoben.
    pub fn move_wt(&self, hwnd: Hwnd, rect: Rect) {
        self.0.lock().unwrap().wt.iter_mut().filter(|(w, _)| w.hwnd == hwnd).for_each(|(_, r)| *r = rect);
    }
    /// Fenster, die gerade maximiert sind.
    pub fn maximized(&self) -> Vec<Hwnd> {
        self.0.lock().unwrap().maximized.clone()
    }
    /// Fenster, die minimiert werden sollten, in dieser Reihenfolge.
    pub fn minimized(&self) -> Vec<Hwnd> {
        self.0.lock().unwrap().minimized.clone()
    }
    /// Neue Auflösung des Hauptmonitors (Fläche und Arbeitsfläche).
    pub fn resize_primary(&self, rect: Rect, work: Rect) {
        let mut d = self.0.lock().unwrap();
        if d.monitors.is_empty() {
            d.monitors = default_monitors();
        }
        if let Some(m) = d.monitors.iter_mut().find(|m| m.primary) {
            m.rect = rect;
            m.work = work;
        }
    }
    /// Der zuletzt dazugestellte Monitor ist weg.
    pub fn drop_monitor(&self) {
        self.0.lock().unwrap().monitors.pop();
    }
    /// Einen weiteren Monitor dazustellen (ohne Aufruf gibt es nur den 1920er bei 0,0).
    pub fn add_monitor(&self, rect: Rect, work: Rect, scale: f64) {
        let mut d = self.0.lock().unwrap();
        if d.monitors.is_empty() {
            d.monitors = default_monitors();
        }
        let n = d.monitors.len() as isize + 1;
        d.monitors.push(Monitor { handle: n, rect, work, primary: false, device: format!("D{n}"), scale, refresh_hz: None });
    }
}

fn default_monitors() -> Vec<Monitor> {
    let r = Rect::new(0, 0, 1920, 1080);
    vec![Monitor { handle: 1, rect: r, work: Rect::new(0, 0, 1920, 1040), primary: true, device: "D1".into(), scale: 1.0, refresh_hz: None }]
}

impl Desktop for FakeDesktop {
    fn foreground(&self) -> Option<WindowInfo> {
        self.0.lock().unwrap().fg.clone()
    }
    fn is_minimized(&self, hwnd: Hwnd) -> bool {
        self.0.lock().unwrap().wt.iter().any(|(w, _)| w.hwnd == hwnd && w.minimized)
    }
    fn is_maximized(&self, hwnd: Hwnd) -> bool {
        self.0.lock().unwrap().maximized.contains(&hwnd)
    }
    fn class_windows(&self, _: &str) -> Vec<ClassWindow> {
        self.0.lock().unwrap().wt.iter().map(|(w, _)| w.clone()).collect()
    }
    /// Ein maximiertes Fenster füllt die Arbeitsfläche der Hauptanzeige.
    fn window_rect(&self, hwnd: Hwnd) -> Option<Rect> {
        if self.0.lock().unwrap().maximized.contains(&hwnd) {
            return self.work_area(0, 0);
        }
        self.resting_rect(hwnd)
    }
    fn resting_rect(&self, hwnd: Hwnd) -> Option<Rect> {
        self.0.lock().unwrap().wt.iter().find(|(w, _)| w.hwnd == hwnd).map(|(_, r)| *r)
    }
    fn monitors(&self) -> Vec<Monitor> {
        let d = self.0.lock().unwrap();
        if d.monitors.is_empty() { default_monitors() } else { d.monitors.clone() }
    }
    fn work_area(&self, x: i32, y: i32) -> Option<Rect> {
        // Die Arbeitsfläche des Monitors unter dem Punkt; ohne eigene Monitore die der
        // Vorgabe (1920 × 1040).
        let d = self.0.lock().unwrap();
        let mons = if d.monitors.is_empty() { default_monitors() } else { d.monitors.clone() };
        Some(mons.iter().find(|m| m.rect.contains(x, y)).map_or(Rect::new(0, 0, 1920, 1040), |m| m.work))
    }
    fn scale_of(&self, _: Hwnd) -> f64 {
        1.0
    }
    fn is_alive(&self, hwnd: Hwnd) -> bool {
        let d = self.0.lock().unwrap();
        d.wt.iter().any(|(w, _)| w.hwnd == hwnd) || d.titles.iter().any(|(h, _)| *h == hwnd)
    }
    fn input_idle_s(&self) -> f64 {
        self.0.lock().unwrap().idle_s
    }
    fn z_order(&self) -> Vec<Hwnd> {
        self.0.lock().unwrap().z.clone()
    }
    /// Die Z-Ordnung, dahinter die Agentenfenster, die noch nie vorn lagen. Ein fremdes
    /// Fenster füllt den ganzen Schirm, minimierte Agenten fehlen.
    fn solid_windows(&self) -> Vec<(Hwnd, Rect)> {
        let d = self.0.lock().unwrap();
        let mut order = d.z.clone();
        order.extend(d.wt.iter().map(|(w, _)| w.hwnd).filter(|h| !d.z.contains(h)));
        order
            .into_iter()
            .filter_map(|h| match d.wt.iter().find(|(w, _)| w.hwnd == h) {
                Some((w, r)) => (!w.minimized).then_some((h, *r)),
                None => Some((h, Rect::new(0, 0, 1920, 1080))),
            })
            .collect()
    }
    fn raise(&self, hwnd: Hwnd) -> Result<()> {
        let mut d = self.0.lock().unwrap();
        d.raised.push(hwnd);
        d.z.retain(|h| *h != hwnd);
        d.z.insert(0, hwnd);
        Ok(())
    }
    fn focus(&self, hwnd: Hwnd) -> Result<bool> {
        self.0.lock().unwrap().focused.push(hwnd);
        Ok(true)
    }
    fn place(&self, hwnd: Hwnd, visible: Rect) -> Result<()> {
        self.0.lock().unwrap().placed.push((hwnd, visible));
        Ok(())
    }
    fn restore(&self, hwnd: Hwnd) -> Result<bool> {
        let mut d = self.0.lock().unwrap();
        d.restored.push(hwnd);
        d.wt.iter_mut().filter(|(w, _)| w.hwnd == hwnd).for_each(|(w, _)| w.minimized = false);
        Ok(true)
    }
    fn minimize(&self, hwnd: Hwnd) -> Result<bool> {
        let mut d = self.0.lock().unwrap();
        d.minimized.push(hwnd);
        d.wt.iter_mut().filter(|(w, _)| w.hwnd == hwnd).for_each(|(w, _)| w.minimized = true);
        Ok(true)
    }
    fn toggle_maximize(&self, hwnd: Hwnd, may_restore: bool) -> Result<bool> {
        let mut d = self.0.lock().unwrap();
        let on = !(may_restore && d.maximized.contains(&hwnd));
        if on {
            d.maximized.retain(|h| *h != hwnd);
            d.maximized.push(hwnd);
        } else {
            d.maximized.retain(|h| *h != hwnd);
        }
        Ok(on)
    }
    fn set_corners(&self, hwnd: Hwnd, _: Corners) -> Result<bool> {
        self.0.lock().unwrap().corners.push(hwnd);
        Ok(true)
    }
    fn is_flat(&self, hwnd: Hwnd) -> bool {
        self.0.lock().unwrap().shadows.iter().rev().find(|(h, _)| *h == hwnd).is_some_and(|(_, on)| !on)
    }
    fn set_shadow(&self, hwnd: Hwnd, on: bool) -> Result<bool> {
        self.0.lock().unwrap().shadows.push((hwnd, on));
        Ok(true)
    }
    fn set_border(&self, hwnd: Hwnd, rgb: u32) -> Result<bool> {
        self.0.lock().unwrap().borders.push((hwnd, rgb));
        Ok(true)
    }
    fn light_theme(&self) -> Option<bool> {
        self.0.lock().unwrap().light
    }
    fn find_window(&self, _: &str, title: &str) -> Option<Hwnd> {
        let d = self.0.lock().unwrap();
        d.wt.iter().chain(d.hidden.iter()).find(|(w, _)| w.title == title).map(|(w, _)| w.hwnd)
    }
    fn hidden_by_deck(&self, hwnd: Hwnd) -> bool {
        self.0.lock().unwrap().visibility.contains(&(hwnd, false))
    }
    fn set_visible(&self, hwnd: Hwnd, visible: bool) -> Result<bool> {
        let mut g = self.0.lock().unwrap();
        let d = &mut *g;
        d.visibility.push((hwnd, visible));
        if !visible && d.type_on_hide {
            d.idle_s = 0.0;
        }
        let (from, to) = if visible { (&mut d.hidden, &mut d.wt) } else { (&mut d.wt, &mut d.hidden) };
        let Some(i) = from.iter().position(|(w, _)| w.hwnd == hwnd) else { return Ok(false) };
        to.push(from.remove(i));
        Ok(true)
    }
    fn join_taskbar_group(&self, hwnd: Hwnd, group: &TaskbarGroup) -> Result<()> {
        self.0.lock().unwrap().grouped.push((hwnd, group.app_id.clone()));
        Ok(())
    }
    fn curtain(&self, _: &[Rect]) -> Option<Box<dyn deck_win::effects::Curtain>> {
        let mut d = self.0.lock().unwrap();
        d.curtains += usize::from(d.curtain);
        d.curtain.then(|| Box::new(FakeCurtain) as Box<dyn deck_win::effects::Curtain>)
    }
}

/// Vorhang ohne Bild und ohne Wartezeit.
struct FakeCurtain;

impl deck_win::effects::Curtain for FakeCurtain {
    fn wait(&self, _: std::time::Duration) {}
    fn lift(self: Box<Self>) {}
}

/// Prozesse: `pid → Startzeit`; merkt sich, was beendet werden sollte.
#[derive(Default)]
pub struct FakeProcesses {
    pub alive: Mutex<BTreeMap<u32, u64>>,
    pub killed: Mutex<Vec<u32>>,
    /// Beenden scheitert (kein Zugriff): nichts wird vermerkt.
    pub refuse_kill: AtomicBool,
    /// Beenden meldet einen Fehler, die Prozesse sind aber weg (ein Unterprozess blieb).
    pub kill_partly: AtomicBool,
    /// Die Prozessliste; `None` = nicht lesbar.
    pub listed: Mutex<Option<Vec<ProcessInfo>>>,
}

impl Processes for FakeProcesses {
    fn list(&self) -> Option<Vec<ProcessInfo>> {
        self.listed.lock().unwrap().clone()
    }
    fn process_start(&self, pid: u32) -> Option<u64> {
        self.alive.lock().unwrap().get(&pid).copied()
    }
    fn kill_tree(&self, pid: u32) -> Result<()> {
        if self.refuse_kill.load(Ordering::SeqCst) {
            return Err(deck_win::Error::Rejected("kein Zugriff".into()));
        }
        self.killed.lock().unwrap().push(pid);
        if self.kill_partly.load(Ordering::SeqCst) {
            self.alive.lock().unwrap().remove(&pid);
            return Err(deck_win::Error::Helper("taskkill endete mit 255".into()));
        }
        Ok(())
    }
}

#[derive(Default)]
pub struct FakeConsole(pub Mutex<Vec<(u32, Vec<Step>)>>);

impl ConsoleInput for FakeConsole {
    fn send(&self, pid: u32, steps: &[Step]) -> Result<usize> {
        self.0.lock().unwrap().push((pid, steps.to_vec()));
        Ok(steps.len())
    }
}

#[derive(Default)]
pub struct FakeLauncher(pub Mutex<Vec<Vec<String>>>);

impl Launcher for FakeLauncher {
    fn launch(&self, argv: &[String]) -> bool {
        self.0.lock().unwrap().push(argv.to_vec());
        true
    }
}

/// Konto-Ordner ohne Platte: merkt sich, was angelegt, nachgepflegt und entfernt werden
/// sollte; angemeldet ist ein Ordner, sobald der Test es sagt.
#[derive(Default)]
pub struct FakeAccountDirs {
    pub created: Mutex<Vec<PathBuf>>,
    pub repaired: Mutex<Vec<PathBuf>>,
    pub removed: Mutex<Vec<PathBuf>>,
    /// Konfigurationsordner → E-Mail der Anmeldung.
    signed_in: Mutex<BTreeMap<PathBuf, String>>,
    /// Entfernen scheitert (Datei gesperrt).
    pub refuse_remove: AtomicBool,
}

impl FakeAccountDirs {
    /// Das Konto in diesem Ordner ist angemeldet.
    pub fn sign_in_dir(&self, dir: &Path, mail: &str) {
        self.signed_in.lock().unwrap().insert(dir.to_path_buf(), mail.into());
    }
    pub fn sign_out_dir(&self, dir: &Path) {
        self.signed_in.lock().unwrap().remove(dir);
    }
}

impl AccountDirs for FakeAccountDirs {
    fn create(&self, _: &Path, _: &Path, dir: &Path) -> std::io::Result<LinkReport> {
        self.created.lock().unwrap().push(dir.to_path_buf());
        Ok(LinkReport::default())
    }
    fn repair(&self, _: &Path, dir: &Path) -> LinkReport {
        self.repaired.lock().unwrap().push(dir.to_path_buf());
        LinkReport::default()
    }
    fn remove(&self, dir: &Path) -> std::io::Result<()> {
        if self.refuse_remove.load(Ordering::SeqCst) {
            return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "gesperrt"));
        }
        self.removed.lock().unwrap().push(dir.to_path_buf());
        Ok(())
    }
    fn sign_in(&self, credentials: &Path, _: &Path) -> SignIn {
        let dir = credentials.parent().unwrap_or(credentials);
        match self.signed_in.lock().unwrap().get(dir) {
            // Konto = die Adresse ohne Domäne: so lässt sich im Test ablesen, wer gemeint ist.
            Some(mail) => SignIn { signed_in: true, mail: Some(mail.clone()), owner: Some(Owner { account: mail.split('@').next().unwrap_or("").into(), org: "org".into() }) },
            None => SignIn::default(),
        }
    }
}

/// Hintergrund-Chats nach Vorgabe des Tests; `stop` antwortet sofort.
#[derive(Default)]
pub struct FakeBackground {
    pub running: Mutex<BTreeMap<String, String>>,
    pub stopped: Mutex<Vec<String>>,
    pub refuse: AtomicBool,
}

impl BackgroundChats for FakeBackground {
    fn find(&self, _: &Path, session_id: &str) -> Option<Job> {
        self.running.lock().unwrap().get(session_id).map(|j| Job { id: j.clone(), config_dir: None })
    }
    fn stop(&self, job: Job, done: Done) {
        if self.refuse.load(Ordering::SeqCst) {
            return done(Err("Zeitlimit".into()));
        }
        self.running.lock().unwrap().retain(|_, j| *j != job.id);
        self.stopped.lock().unwrap().push(job.id);
        done(Ok(()));
    }
}

/// Sitzung von Windows nach Vorgabe des Tests (Systemstart, Anmeldung).
#[derive(Default)]
pub struct FakeSession(pub Mutex<deck_core::restore::SessionKey>);

impl FakeSession {
    pub fn set(&self, boot: f64, logon: f64) {
        *self.0.lock().unwrap() = deck_core::restore::SessionKey { boot, logon };
    }
}

impl crate::restore::SystemSession for FakeSession {
    fn key(&self) -> deck_core::restore::SessionKey {
        *self.0.lock().unwrap()
    }
}
