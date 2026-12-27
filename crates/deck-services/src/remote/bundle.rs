//! Die Programme für den Server (`bin\linux`) samt Aussehen der Deck-Agenten, als `tar`
//! durch ssh. Kein scp: manche Server haben kein sftp.

use std::path::Path;
use std::time::Duration;

use deck_core::remote::host::Host;
use deck_core::remote::launch::{BASE, SERVER_EXE};

use super::ssh::{Problem, Ssh};
use crate::worker::line::{MOD_DIR, MOD_FILES};

pub const PROGRAMS: [&str; 3] = [SERVER_EXE, "deck-report", "deck-statusline"];

/// Im PATH der Chats auf dem Server, damit `deck-worker` dort heißt wie auf dem Laptop.
const DECK_WORKER: &str = "#!/bin/sh\nexec \"$(dirname \"$0\")/deck-server\" worker \"$@\"\n";

/// Ebenso `deck-laptop`.
const DECK_LAPTOP: &str = "#!/bin/sh\nexec \"$(dirname \"$0\")/deck-server\" laptop \"$@\"\n";

/// Ebenso `deck-chat`.
const DECK_CHAT: &str = "#!/bin/sh\nexec \"$(dirname \"$0\")/deck-server\" chat \"$@\"\n";

pub struct TarFile {
    pub path: String,
    pub bytes: Vec<u8>,
    pub executable: bool,
}

fn header(name: &[u8], size: usize, mode: u32, kind: u8) -> [u8; 512] {
    let mut h = [0u8; 512];
    h[..name.len().min(100)].copy_from_slice(&name[..name.len().min(100)]);
    let mut put = |at: usize, text: String| h[at..at + text.len()].copy_from_slice(text.as_bytes());
    put(100, format!("{mode:07o}"));
    put(108, "0000000".into());
    put(116, "0000000".into());
    put(124, format!("{size:011o}"));
    put(136, "00000000000".into());
    put(148, " ".repeat(8));
    put(257, "ustar  ".into());
    h[156] = kind;
    let sum: u32 = h.iter().map(|b| u32::from(*b)).sum();
    h[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
    h
}

/// Ein `tar`-Archiv (GNU, lange Namen mit eigenem Eintrag).
pub fn tar(files: &[TarFile]) -> Vec<u8> {
    let mut out = Vec::new();
    let body = |out: &mut Vec<u8>, b: &[u8]| {
        out.extend_from_slice(b);
        out.resize(out.len().next_multiple_of(512), 0);
    };
    for f in files {
        let name = f.path.as_bytes();
        if name.len() > 99 {
            let mut long = name.to_vec();
            long.push(0);
            out.extend_from_slice(&header(b"././@LongLink", long.len(), 0o644, b'L'));
            body(&mut out, &long);
        }
        out.extend_from_slice(&header(name, f.bytes.len(), if f.executable { 0o755 } else { 0o644 }, b'0'));
        body(&mut out, &f.bytes);
    }
    out.resize(out.len() + 1024, 0);
    out
}

pub struct Bundle {
    /// Fassung und Prüfsumme: ein anderer Inhalt liegt in einem anderen Ordner.
    pub stamp: String,
    files: Vec<TarFile>,
}

fn fnv(h: u64, bytes: &[u8]) -> u64 {
    bytes.iter().fold(h, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3))
}

impl Bundle {
    /// `linux` = `bin\linux` des Decks, `claude_dir` = Claudes Ordner auf dem Laptop.
    pub fn load(linux: &Path, claude_dir: &Path) -> Result<Bundle, String> {
        let mut files = Vec::new();
        for p in PROGRAMS {
            let bytes = std::fs::read(linux.join(p)).map_err(|e| format!("REMOTE_PROGRAMS_MISSING: {p} ({:?})", e.kind()))?;
            files.push(TarFile { path: p.into(), bytes, executable: true });
        }
        for (name, text) in [("deck-worker", DECK_WORKER), (deck_core::remote::sync::ask::COMMAND, DECK_LAPTOP), (deck_core::chats::COMMAND, DECK_CHAT)] {
            files.push(TarFile { path: name.into(), bytes: text.into(), executable: true });
        }
        for (name, text) in MOD_FILES {
            files.push(TarFile { path: format!("{MOD_DIR}/{name}"), bytes: text.replace('\r', "").into(), executable: false });
        }
        for (from, to) in [("agent-deck-wt.settings.json", "agent.settings.json"), ("themes/papier.json", "theme.json")] {
            if let Ok(bytes) = std::fs::read(claude_dir.join(from)) {
                files.push(TarFile { path: to.into(), bytes, executable: false });
            }
        }
        let sum = files.iter().fold(0xcbf2_9ce4_8422_2325, |h, f| fnv(fnv(h, f.path.as_bytes()), &f.bytes));
        let version = env!("CARGO_PKG_VERSION").replace('.', "-");
        Ok(Bundle { stamp: format!("{version}-{sum:016x}"), files })
    }

    pub fn upload(&self, ssh: &dyn Ssh, host: &Host) -> Result<(), (Problem, String)> {
        let (dir, s) = (format!("$HOME/{BASE}/bin"), &self.stamp);
        // Erst daneben auspacken, dann umbenennen: ein abgebrochenes Kopieren sieht nie fertig aus.
        let cmd = format!("sh -c 'mkdir -p \"{dir}\" && t=\"{dir}/{s}.$$\" && mkdir \"$t\" && tar xf - -C \"$t\" && {{ [ -d \"{dir}/{s}\" ] || mv \"$t\" \"{dir}/{s}\"; }}; r=$?; rm -rf \"$t\"; exit $r'");
        let out = ssh.run(host, &cmd, &tar(&self.files), Duration::from_secs(180)).map_err(|e| (Problem::Unreachable, e))?;
        if out.code == 0 { Ok(()) } else { Err((Problem::of(out.code, &out.stderr), format!("REMOTE_UPLOAD_FAILED: Exit {}", out.code))) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_archive_unpacks_with_the_tar_of_windows_even_with_a_long_name() {
        let long = format!("{}/ä.md", "ordner-mit-langem-namen/".repeat(6).trim_end_matches('/'));
        let files = [TarFile { path: "deck-server".into(), bytes: vec![7; 1300], executable: true }, TarFile { path: long.clone(), bytes: b"x".to_vec(), executable: false }];
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a.tar"), tar(&files)).unwrap();
        let exe = std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32").join("tar.exe");
        let ok = std::process::Command::new(exe).args(["xf", "a.tar"]).current_dir(d.path()).status().unwrap().success();
        assert!(ok);
        assert_eq!(std::fs::read(d.path().join("deck-server")).unwrap(), vec![7; 1300]);
        assert!(d.path().join(long.split("/ä").next().unwrap()).is_dir());
    }

    #[test]
    fn other_content_means_another_folder_and_a_missing_program_an_error() {
        let d = tempfile::tempdir().unwrap();
        assert!(Bundle::load(d.path(), d.path()).is_err());
        for p in PROGRAMS {
            std::fs::write(d.path().join(p), p).unwrap();
        }
        let first = Bundle::load(d.path(), d.path()).unwrap();
        let there = |p: &str| first.files.iter().find(|f| f.path == p);
        for p in ["deck-worker", "deck-chat"] {
            assert!(there(p).is_some_and(|f| f.executable && !f.bytes.contains(&b'\r')), "{p}");
        }
        assert!(there("mod/arbeiter-zeile/.claude-plugin/plugin.json").is_some());
        let a = first.stamp;
        std::fs::write(d.path().join("deck-report"), "neu").unwrap();
        let b = Bundle::load(d.path(), d.path()).unwrap().stamp;
        assert!(a != b && deck_core::remote::launch::valid_stamp(&a), "{a}");
    }
}
