//! Einrichten im Einstellungsfenster: den Server prüfen und auf Wunsch die eigenen Regeln
//! und Erinnerungen von Claude mitnehmen.

use std::path::{Path, PathBuf};
use std::time::Duration;

use deck_core::claude::summarize::enc_cwd;
use deck_core::remote::Remote;
use deck_core::remote::host::Host;
use deck_core::remote::launch::{BASE, server_program};
use deck_core::remote::probe::{Facts, SCRIPT, parse};

use super::bundle::{TarFile, tar};
use super::ssh::{Problem, Ssh};

const FILE_MAX: u64 = 2 * 1024 * 1024;
const TOTAL_MAX: usize = 64 * 1024 * 1024;
/// Was mitkommt. Nie dabei: Einstellungen, Anmeldung, Verläufe.
const FOLDERS: [&str; 5] = ["rules", "skills", "commands", "agents", "output-styles"];
const SKIPPED: [&str; 4] = [".git", "node_modules", "__pycache__", ".venv"];

pub fn probe(ssh: &dyn Ssh, host: &Host, now: f64) -> Result<Facts, (Problem, String)> {
    let out = ssh.run(host, "sh -s", SCRIPT.replace('\r', "").as_bytes(), Duration::from_secs(60)).map_err(|e| (Problem::Unreachable, e))?;
    match parse(&out.stdout, now) {
        Some(f) => Ok(f),
        None if out.code == 0 => Err((Problem::Broken, "Antwort unvollständig".into())),
        None => Err((Problem::of(out.code, &out.stderr), format!("ssh Exit {}", out.code))),
    }
}

/// Gibt es den Ordner auf dem Server? `path` reist über stdin, an keiner Shell vorbei.
pub fn folder_exists(ssh: &dyn Ssh, host: &Host, path: &str) -> Result<bool, String> {
    let out = ssh.run(host, "sh -c 'IFS= read -r d; [ -d \"$d\" ] && echo agentdeck:dir'", format!("{path}\n").as_bytes(), Duration::from_secs(30))?;
    if out.code == deck_core::remote::launch::EXIT_SSH {
        return Err(Problem::of(out.code, &out.stderr).code().into());
    }
    Ok(out.stdout.contains("agentdeck:dir"))
}

fn collect(dir: &Path, target: &str, depth: usize, out: &mut Vec<(PathBuf, String)>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        // Oberste Ebene folgt Verknüpfungen (Skills liegen oft so da), tiefer könnten sie kreisen.
        let meta = if depth == 0 { std::fs::metadata(e.path()) } else { e.metadata() };
        let Ok(m) = meta else { continue };
        let to = format!("{target}/{name}");
        if m.is_dir() && depth < 8 && !SKIPPED.contains(&name.as_str()) {
            collect(&e.path(), &to, depth + 1, out);
        } else if m.is_file() && m.len() <= FILE_MAX {
            out.push((e.path(), to));
        }
    }
}

/// Dateien, die mitkommen: (hier, Pfad unter `$HOME` dort). Erinnerungen hängen am Pfad des
/// Projekts; was unter dem Repos-Ordner liegt, bekommt den Pfad auf dem Server.
fn wanted(claude_dir: &Path, local_root: &str, remote: &Remote) -> Vec<(PathBuf, String)> {
    let mut out = Vec::new();
    let main = claude_dir.join("CLAUDE.md");
    if main.is_file() {
        out.push((main, ".claude/CLAUDE.md".into()));
    }
    for f in FOLDERS {
        collect(&claude_dir.join(f), &format!(".claude/{f}"), 0, &mut out);
    }
    let (here, there) = (enc_cwd(local_root.trim_end_matches(['\\', '/'])).to_lowercase(), enc_cwd(&remote.repos_root));
    for e in std::fs::read_dir(claude_dir.join("projects")).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Some(rest) = name.get(here.len()..).filter(|r| name.to_lowercase().starts_with(&here) && (r.is_empty() || r.starts_with('-'))) else { continue };
        collect(&e.path().join("memory"), &format!(".claude/projects/{there}{rest}/memory"), 1, &mut out);
    }
    out
}

/// Kopiert Regeln und Erinnerungen; liefert, wie viele Dateien neu oder geändert waren.
pub fn copy_rules(ssh: &dyn Ssh, remote: &Remote, stamp: &str, claude_dir: &Path, local_root: &str) -> Result<usize, String> {
    let mut files = Vec::new();
    let mut total = 0;
    for (from, path) in wanted(claude_dir, local_root, remote) {
        let Ok(bytes) = std::fs::read(&from) else { continue };
        total += bytes.len();
        if total > TOTAL_MAX {
            return Err("REMOTE_RULES_TOO_BIG".into());
        }
        files.push(TarFile { path, bytes, executable: false });
    }
    if files.is_empty() {
        return Ok(0);
    }
    let cmd = format!("sh -c 'd=\"$HOME/{BASE}/incoming\"; rm -rf \"$d\" && mkdir -p \"$d\" && tar xf - -C \"$d\" && exec {} adopt'", server_program(stamp).replacen('~', "$HOME", 1));
    let out = ssh.run(&remote.host, &cmd, &tar(&files), Duration::from_secs(180))?;
    let taken = out.stdout.lines().find_map(|l| l.strip_prefix("agentdeck:adopted=")?.split(' ').next()?.parse().ok());
    taken.filter(|_| out.code == 0).ok_or_else(|| format!("REMOTE_RULES_FAILED: Exit {}", out.code))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_and_memories_go_along_but_never_settings_or_logins() {
        let d = tempfile::tempdir().unwrap();
        let put = |p: &str| {
            let f = d.path().join(p);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, "x").unwrap();
        };
        for p in [
            "CLAUDE.md", "settings.json", ".credentials.json", "rules/a.md", "skills/s/SKILL.md", "skills/s/node_modules/x.js",
            "projects/c--dev-Repos-api/memory/MEMORY.md", "projects/C--dev-Repos/memory/a.md", "projects/C--dev-Repos/1.jsonl", "projects/C--dev-Other/memory/b.md",
        ] {
            put(p);
        }
        let r = Remote { repos_root: "/home/dev/repos".into(), home: "/home/dev".into(), ..Default::default() };
        let mut got: Vec<String> = wanted(d.path(), r"C:\dev\Repos", &r).into_iter().map(|(_, t)| t).collect();
        got.sort();
        assert_eq!(got, [
            ".claude/CLAUDE.md", ".claude/projects/-home-dev-repos-api/memory/MEMORY.md", ".claude/projects/-home-dev-repos/memory/a.md",
            ".claude/rules/a.md", ".claude/skills/s/SKILL.md",
        ]);
    }
}
