//! Hintergrund-Chats von Claude Code finden und beenden (Regeln:
//! `deck_core::claude::background`).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use deck_core::claude::background::{Background, config_dir, parse};
use deck_win::which;

use crate::guard;
use crate::summary_run::run_piped;

const STOP_WAIT: Duration = Duration::from_secs(20);

/// Ein laufender Hintergrund-Chat und der Kontoordner seines Dienstes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    pub id: String,
    pub config_dir: Option<PathBuf>,
}

pub type Done = Box<dyn FnOnce(Result<(), String>) + Send>;

pub trait BackgroundChats: Send + Sync {
    /// Läuft die Session gerade im Hintergrund?
    fn find(&self, claude_dir: &Path, session_id: &str) -> Option<Job>;
    /// Beenden, ohne den Aufrufer aufzuhalten; `done` bekommt das Ergebnis.
    fn stop(&self, job: Job, done: Done);
}

pub struct ClaudeBackground;

impl BackgroundChats for ClaudeBackground {
    fn find(&self, claude_dir: &Path, session_id: &str) -> Option<Job> {
        find_in(claude_dir, session_id, &|b| {
            deck_win::procs::process_start(b.pid).is_some_and(|now| b.started.is_none_or(|then| now == then))
        })
    }

    fn stop(&self, job: Job, done: Done) {
        std::thread::spawn(move || done(stop(&job)));
    }
}

fn find_in(claude_dir: &Path, session_id: &str, alive: &dyn Fn(&Background) -> bool) -> Option<Job> {
    let found = fs::read_dir(claude_dir.join("sessions"))
        .ok()?
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .filter_map(|e| parse(&fs::read(e.path()).ok()?))
        .find(|b| b.session_id == session_id && alive(b))?;
    let state = fs::read(claude_dir.join("jobs").join(&found.job).join("state.json")).unwrap_or_default();
    Some(Job { id: found.job, config_dir: config_dir(&state).map(PathBuf::from) })
}

fn stop(job: &Job) -> Result<(), String> {
    guard::check("Hintergrund-Chat beenden").map_err(|e| e.to_string())?;
    let exe = which::claude(&deck_core::paths::home_dir()).ok_or("claude nicht gefunden")?;
    let mut cmd = Command::new(exe);
    cmd.args(["stop", &job.id]);
    match &job.config_dir {
        Some(dir) => cmd.env("CLAUDE_CONFIG_DIR", dir),
        None => cmd.env_remove("CLAUDE_CONFIG_DIR"),
    };
    run_piped(cmd, "", STOP_WAIT).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_background_chat_is_found_by_its_session_only_while_its_process_lives() {
        let d = tempfile::tempdir().unwrap();
        fs::create_dir_all(d.path().join("sessions")).unwrap();
        fs::create_dir_all(d.path().join("jobs").join("j1")).unwrap();
        fs::write(d.path().join("sessions").join("7.json"), br#"{"pid":7,"sessionId":"s1","kind":"bg","jobId":"j1"}"#).unwrap();
        fs::write(d.path().join("sessions").join("8.json"), br#"{"pid":8,"sessionId":"s2","kind":"interactive"}"#).unwrap();
        fs::write(d.path().join("jobs").join("j1").join("state.json"), br#"{"providerEnv":{"CLAUDE_CONFIG_DIR":"C:\\k\\a2"}}"#).unwrap();
        assert_eq!(find_in(d.path(), "s1", &|_| true), Some(Job { id: "j1".into(), config_dir: Some(r"C:\k\a2".into()) }));
        assert_eq!(find_in(d.path(), "s1", &|_| false), None);
        assert_eq!(find_in(d.path(), "s2", &|_| true), None, "ein Chat im Fenster");
        assert_eq!(find_in(&d.path().join("fehlt"), "s1", &|_| true), None);
    }

    #[test]
    fn unit_tests_never_stop_a_real_chat() {
        assert!(stop(&Job { id: "j1".into(), config_dir: None }).is_err());
    }
}
