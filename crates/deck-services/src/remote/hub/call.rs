//! Einzelne Aufrufe neben der ständigen Verbindung. Nie unter der Sperre des Decks: sie
//! warten auf ssh.

use deck_core::remote::launch::{EXIT_BUSY, EXIT_MISSING, EXIT_SSH, GitCall, encode};
use deck_core::remote::moving::{ANSWER, Ask, Known, Landed};
use deck_core::remote::slots::valid_name;

use super::*;
use crate::remote::bundle::{TarFile, tar};
use crate::remote::ssh::Output;

const FAILED: &str = "REMOTE_MOVE_FAILED";

impl Hub {
    fn call(&self, host: &str, args: &str, stdin: &[u8], timeout: Duration) -> Result<Output, String> {
        let remote = self.lock().remote.clone().filter(|r| r.host.to_string() == host).ok_or("REMOTE_NOT_CONFIGURED")?;
        let out = self.shared.ssh.run(&remote.host, &format!("{} {args}", server_program(&self.stamp()?)), stdin, timeout)?;
        match out.code {
            EXIT_SSH => Err(Problem::of(out.code, &out.stderr).code().into()),
            // Nach einem Update des Decks kopiert erst die nächste Verbindung die neuen.
            EXIT_MISSING => Err("REMOTE_PROGRAM_MISSING".into()),
            _ => Ok(out),
        }
    }

    /// git auf dem Server `host`: (Exit-Code, Ausgabe). [`EXIT_BUSY`] = in dem worktree
    /// arbeitet dort jemand, er wurde nicht entfernt.
    pub fn git(&self, host: &str, dir: &str, args: &[&str], timeout: Duration) -> Result<(i32, String), String> {
        let call = GitCall { dir: dir.into(), args: args.iter().map(|a| a.to_string()).collect() };
        self.call(host, &format!("git {}", encode(&call)), b"", timeout).map(|o| (o.code, o.stdout))
    }

    pub(super) fn own_call(&self, args: &str, stdin: &[u8], timeout: Duration) -> Result<Output, String> {
        let host = self.lock().remote.as_ref().map(|r| r.host.to_string()).ok_or("REMOTE_NOT_CONFIGURED")?;
        self.call(&host, args, stdin, timeout)
    }

    /// Welche Commits der Server schon hat (`remote::moving`).
    pub fn known(&self, ask: &Ask) -> Result<Known, String> {
        let input = serde_json::to_vec(ask).map_err(|e| e.to_string())?;
        answered(&self.own_call("known", &input, Duration::from_secs(60))?, ANSWER, FAILED)
    }

    /// Einen Chat hinbringen (`remote::moving`).
    pub fn receive(&self, files: &[TarFile]) -> Result<Landed, String> {
        answered(&self.own_call("receive", &tar(files), Duration::from_secs(1800))?, ANSWER, FAILED)
    }

    /// Ein Bild (PNG) in die Eingabe des Agenten im Slot legen.
    pub fn paste_picture(&self, slot: &str, png: &[u8]) -> Result<(), String> {
        let (host, name) = {
            let i = self.lock();
            let host = i.remote.as_ref().map(|r| r.host.to_string()).ok_or("REMOTE_NOT_CONFIGURED")?;
            (host, i.slots.name_of(slot).filter(|n| valid_name(n)).ok_or("REMOTE_NAME_INVALID")?.to_string())
        };
        match self.call(&host, &format!("paste {name}"), png, Duration::from_secs(60))? {
            o if o.code == 0 => Ok(()),
            o => Err(format!("REMOTE_PICTURE_FAILED: Exit {}", o.code)),
        }
    }
}

/// Die Antwortzeile nach `mark`, sonst der gemeldete Code oder `or`.
pub(super) fn answered<T: serde::de::DeserializeOwned>(o: &Output, mark: &str, or: &str) -> Result<T, String> {
    let found = o.stdout.lines().find_map(|l| serde_json::from_str(l.strip_prefix(mark)?).ok());
    let why = || o.stderr.lines().rev().find_map(|l| l.strip_prefix("Agent Deck: ")).unwrap_or(or).to_string();
    found.filter(|_| o.code == 0).ok_or_else(|| format!("{} (Exit {})", why(), o.code))
}

/// Meldet der Server, dass der worktree noch in Gebrauch ist?
pub fn is_busy(code: i32) -> bool {
    code == EXIT_BUSY
}
