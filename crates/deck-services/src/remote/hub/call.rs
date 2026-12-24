//! Einzelne Aufrufe neben der ständigen Verbindung. Nie unter der Sperre des Decks: sie
//! warten auf ssh.

use deck_core::remote::launch::{EXIT_BUSY, EXIT_MISSING, EXIT_SSH, GitCall, encode};
use deck_core::remote::slots::valid_name;

use super::*;
use crate::remote::ssh::Output;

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

/// Meldet der Server, dass der worktree noch in Gebrauch ist?
pub fn is_busy(code: i32) -> bool {
    code == EXIT_BUSY
}
