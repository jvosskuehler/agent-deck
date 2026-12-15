//! Selbst-Update: sieht beim neuesten Release auf GitHub nach, lädt Paket und Installer
//! nach `%LOCALAPPDATA%\claude-agent-deck\update\<tag>\` und startet den Installer, sobald
//! kein Agent arbeitet. Der beendet das Deck, ersetzt die Programme und startet es neu
//! (`install.ps1 -Package … -NonInteractive`, wie ein Update von Hand). Regeln in
//! `deck_core::update`.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use deck_core::paths::atomic_write;
use deck_core::update::{self, Attempt, Release};
use serde_json::Value;

#[path = "updater_net.rs"]
mod net;
pub use net::{PowerShellLauncher, UreqReleases};

/// GitHub: neuestes Release lesen und eine Datei laden.
pub trait ReleaseSource: Send + Sync {
    fn latest(&self, repo: &str) -> Result<Value, String>;
    /// Lädt `url` nach `dest` und gibt die Zahl der Bytes zurück.
    fn download(&self, url: &str, dest: &Path) -> Result<u64, String>;
}

/// Startet den Installer als eigenen Prozess, der das Deck überlebt.
pub trait Launcher: Send + Sync {
    fn run(&self, script: &Path, zip: &Path, log: &Path) -> Result<(), String>;
}

/// Was ein Blick ergeben hat, fürs Protokoll.
#[derive(Debug, Clone, PartialEq)]
pub enum UpdateEvent {
    /// Der letzte Installer hat diese Version eingespielt.
    Installed { tag: String },
    /// Der letzte Installer lief, die Version ist aber noch die alte.
    NotInstalled { tag: String, tries: u32 },
    /// Neueste Version läuft schon (nur beim ersten Blick und nach einem Fehler gemeldet).
    UpToDate { tag: String },
    Downloaded { tag: String },
    /// Der Installer läuft; das Deck wird gleich beendet.
    Installing { tag: String },
    /// Diese Version hat ihre Versuche verbraucht.
    GaveUp { tag: String },
    Failed { step: &'static str, why: String },
}

#[derive(Default)]
struct Inner {
    next_check: Option<f64>,
    ready: Option<Ready>,
    gave_up: Option<String>,
    healthy: bool,
}

#[derive(Clone)]
struct Ready {
    tag: String,
    script: PathBuf,
    zip: PathBuf,
}

pub struct Updater {
    source: Arc<dyn ReleaseSource>,
    launcher: Arc<dyn Launcher>,
    current: String,
    dir: PathBuf,
    ledger: PathBuf,
    log: PathBuf,
    inner: Mutex<Inner>,
    enabled: AtomicBool,
    busy: AtomicBool,
}

impl Updater {
    /// `current`: Version des laufenden Decks; `app_dir`: dort liegen `update.json`,
    /// `update.log` und der Ordner `update`.
    pub fn new(source: Arc<dyn ReleaseSource>, launcher: Arc<dyn Launcher>, current: &str, app_dir: &Path) -> Updater {
        Updater {
            source,
            launcher,
            current: current.to_string(),
            dir: app_dir.join("update"),
            ledger: app_dir.join("update.json"),
            log: app_dir.join("update.log"),
            inner: Mutex::new(Inner::default()),
            enabled: AtomicBool::new(true),
            busy: AtomicBool::new(true),
        }
    }

    /// Vom Takt des Decks: Selbst-Update an? Arbeitet gerade ein Agent?
    pub fn set_gate(&self, enabled: bool, busy: bool) {
        self.enabled.store(enabled, Ordering::Relaxed);
        self.busy.store(busy, Ordering::Relaxed);
    }

    /// Einmal beim Start: Ergebnis des letzten Installers festhalten, Reste wegräumen.
    pub fn settle(&self, now: f64) -> Option<UpdateEvent> {
        self.inner().next_check = Some(now + update::FIRST_CHECK_S);
        let last = self.attempt()?;
        if update::installed(Some(&last), &self.current) {
            let _ = std::fs::remove_file(&self.ledger);
            let _ = std::fs::remove_dir_all(&self.dir);
            return Some(UpdateEvent::Installed { tag: last.tag });
        }
        if update::is_newer(&self.current, &last.tag) {
            return Some(UpdateEvent::NotInstalled { tag: last.tag, tries: last.tries });
        }
        let _ = std::fs::remove_file(&self.ledger);
        None
    }

    /// Ein Schritt: installieren, wenn bereit und ruhig, sonst nachsehen, wenn fällig.
    pub fn tick(&self, now: f64) -> Vec<UpdateEvent> {
        if !self.enabled.load(Ordering::Relaxed) {
            return Vec::new();
        }
        let ready = self.inner().ready.clone();
        if let Some(r) = ready {
            return if self.busy.load(Ordering::Relaxed) { Vec::new() } else { self.install(r, now) };
        }
        let due = self.inner().next_check.is_some_and(|t| now >= t);
        if due { self.check(now) } else { Vec::new() }
    }

    fn check(&self, now: f64) -> Vec<UpdateEvent> {
        let fail = |step, why: String| {
            let mut inner = self.inner();
            inner.next_check = Some(now + update::RETRY_S);
            inner.healthy = false;
            vec![UpdateEvent::Failed { step, why }]
        };
        let json = match self.source.latest(update::RELEASE_REPO) {
            Ok(j) => j,
            Err(e) => return fail("check", e),
        };
        let Some(rel) = update::pick(&json) else {
            return fail("check", "Release ohne Paket oder Installer".into());
        };
        let mut out = Vec::new();
        {
            let mut inner = self.inner();
            inner.next_check = Some(now + update::CHECK_EVERY_S);
            if !update::is_newer(&self.current, &rel.tag) {
                if !inner.healthy {
                    out.push(UpdateEvent::UpToDate { tag: rel.tag });
                }
                inner.healthy = true;
                return out;
            }
            let last = self.attempt();
            if !update::may_try(last.as_ref(), &rel.tag, now) {
                // Sonst nur die Pause zwischen zwei Versuchen: still warten.
                let exhausted = last.is_some_and(|a| a.tries >= update::MAX_TRIES);
                if exhausted && inner.gave_up.as_deref() != Some(rel.tag.as_str()) {
                    inner.gave_up = Some(rel.tag.clone());
                    out.push(UpdateEvent::GaveUp { tag: rel.tag });
                }
                return out;
            }
        }
        match self.fetch(&rel) {
            Ok(r) => {
                let mut inner = self.inner();
                inner.healthy = true;
                inner.ready = Some(r);
                out.push(UpdateEvent::Downloaded { tag: rel.tag });
                out
            }
            Err(why) => fail("download", why),
        }
    }

    fn fetch(&self, rel: &Release) -> Result<Ready, String> {
        let dir = self.dir.join(&rel.tag);
        let _ = std::fs::remove_dir_all(&self.dir);
        std::fs::create_dir_all(&dir).map_err(|e| format!("Ordner: {e}"))?;
        let zip = dir.join(&rel.zip_name);
        let script = dir.join("install.ps1");
        for (url, dest, size) in [(&rel.zip_url, &zip, rel.zip_size), (&rel.script_url, &script, rel.script_size)] {
            let got = self.source.download(url, dest)?;
            if got != size {
                return Err(format!("{}: {got} statt {size} Bytes", dest.file_name().unwrap_or_default().to_string_lossy()));
            }
        }
        Ok(Ready { tag: rel.tag.clone(), script, zip })
    }

    fn install(&self, r: Ready, now: f64) -> Vec<UpdateEvent> {
        let tries = self.attempt().filter(|a| a.tag == r.tag).map_or(0, |a| a.tries);
        let attempt = Attempt { tag: r.tag.clone(), tries: tries + 1, last_try: now };
        if let Ok(bytes) = serde_json::to_vec_pretty(&attempt) {
            let _ = atomic_write(&self.ledger, &bytes);
        }
        self.inner().ready = None;
        match self.launcher.run(&r.script, &r.zip, &self.log) {
            Ok(()) => vec![UpdateEvent::Installing { tag: r.tag }],
            Err(why) => {
                self.inner().next_check = Some(now + update::RETRY_S);
                vec![UpdateEvent::Failed { step: "install", why }]
            }
        }
    }

    fn attempt(&self) -> Option<Attempt> {
        serde_json::from_slice(&std::fs::read(&self.ledger).ok()?).ok()
    }

    fn inner(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[cfg(test)]
#[path = "updater_tests.rs"]
mod tests;
