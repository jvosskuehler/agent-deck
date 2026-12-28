//! Aufträge der anderen Seite ausführen (`deck_core::chats::task`): `deck-worker` aufrufen und
//! seine Ausgabe zurückgeben.

use std::fs::{self, File};
use std::io;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use deck_core::chats::post::valid_id;
use deck_core::chats::task::{Call, Do, Grant, NO_FOLDER, Report, Task};
use deck_core::orphans::marker::MARKER_VAR;

/// Davor steht, was eine Anmeldeshell von sich aus schreibt.
pub const MARK: &str = "=deck-worker=";
const FORGOTTEN: Duration = Duration::from_secs(3600);

/// `None` als `grant` = hier ist kein Repos-Ordner eingestellt. `worker` liefert den Aufruf von
/// `deck-worker` ohne Argumente, `scratch` ist ein eigener Ordner für Auftrag und Ausgabe.
pub fn execute(task: &Task, grant: Option<&Grant>, scratch: &Path, worker: &dyn Fn() -> Command) -> Report {
    let refuse = |text: String| Report { id: task.id.clone(), code: 1, text };
    let Some(grant) = grant else { return refuse(NO_FOLDER.into()) };
    if !valid_id(&task.id) {
        return refuse("WORKER_ORDER_INVALID".into());
    }
    match grant.call(task).and_then(|c| run(task, c, scratch, worker()).map_err(|e| format!("WORKER_NOT_STARTED ({:?})", e.kind()))) {
        Ok((code, text)) => grant.report(task, code, &text),
        Err(e) => refuse(e),
    }
}

fn run(task: &Task, call: Call, scratch: &Path, mut cmd: Command) -> io::Result<(i32, String)> {
    fs::create_dir_all(scratch)?;
    sweep(scratch);
    let file = |kind: &str| scratch.join(format!("{}.{kind}", task.id));
    cmd.args(&call.args);
    if let Some(p) = &call.prompt {
        fs::write(file("md"), p)?;
        cmd.arg("--prompt-file").arg(file("md"));
    }
    // Der Arbeiter zählt zur Kachel des Chats, der ihn bestellt hat.
    for (key, value) in [("CLAUDE_CODE_SESSION_ID", task.from.as_ref().map(|c| &c.id)), (MARKER_VAR, task.shell.as_ref())] {
        match value {
            Some(v) => cmd.env(key, v),
            None => cmd.env_remove(key),
        };
    }
    // Dateien statt Pipes: der losgelöste Aufseher erbte sie, und das Lesen endete nie.
    let (out, err) = (file("out"), file("err"));
    let status = cmd.stdin(Stdio::null()).stdout(File::create(&out)?).stderr(File::create(&err)?).status()?;
    let read = |p: &Path| {
        let all = String::from_utf8_lossy(&fs::read(p).unwrap_or_default()).into_owned();
        all.split_once(MARK).map_or(all.clone(), |(_, own)| own.trim_start().to_string())
    };
    let code = status.code().unwrap_or(1);
    let text = if code == 0 { read(&out) } else { read(&err) };
    for p in [out, err, file("md")] {
        let _ = fs::remove_file(p);
    }
    Ok((code, text))
}

/// Was unter Windows liegen blieb, weil es ein Aufseher noch offen hielt.
fn sweep(scratch: &Path) {
    for e in fs::read_dir(scratch).into_iter().flatten().flatten() {
        let old = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|a| a > FORGOTTEN);
        if old {
            let _ = fs::remove_file(e.path());
        }
    }
}

/// Fürs Protokoll: wer was wollte, nie der Text.
pub fn summary(task: &Task) -> Option<String> {
    let who = task.from.as_ref().map_or("?".into(), |c| c.address());
    match &task.what {
        Do::Start { cwd, .. } => Some(format!("{who} startet Arbeiter {} in {cwd}", task.name)),
        Do::Send { .. } => Some(format!("{who} schreibt Arbeiter {}", task.name)),
        Do::Stop => Some(format!("{who} beendet Arbeiter {}", task.name)),
        Do::List | Do::Result => None,
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use deck_core::chats::{Chat, Place};

    fn task(what: Do) -> Task {
        let from = Chat { id: "s1".into(), slot: Some("B4".into()), ..Default::default() };
        Task { id: "t-1".into(), name: "bau".into(), what, from: Some(from), shell: None, bypass: Some(true), at: 0.0 }
    }

    fn sh(script: &'static str) -> Command {
        let mut c = Command::new("sh");
        c.args(["-c", script, "sh"]);
        c
    }

    #[test]
    fn without_a_repos_folder_nothing_runs() {
        let d = tempfile::tempdir().unwrap();
        let r = execute(&task(Do::List), None, d.path(), &|| panic!("darf nicht laufen"));
        assert!(r.code == 1 && r.text.starts_with("WORKERS_NO_FOLDER"));
    }

    #[test]
    fn the_order_arrives_as_a_file_and_only_the_own_output_goes_back() {
        let d = tempfile::tempdir().unwrap();
        let g = Grant { from: Place::Laptop, repos_root: d.path().into() };
        let start = Do::Start { cwd: ".".into(), prompt: "--böse \"x\"".into(), model: None, effort: None };
        let seen = d.path().join("seen");
        let script: &'static str = Box::leak(format!("echo Willkommen; echo ={}=; echo \"$@\" $CLAUDE_CODE_SESSION_ID > {s}; shift 7; cat \"$1\" >> {s}; (sleep 30 &)", "deck-worker", s = seen.display()).into_boxed_str());
        let r = execute(&task(start), Some(&g), &d.path().join("s"), &|| sh(script));
        assert_eq!((r.code, r.text.as_str()), (0, "Started bau."), "ein weiterlaufender Aufseher hält nichts auf");
        let seen = fs::read_to_string(seen).unwrap();
        assert!(seen.starts_with("start laptop-bau --cwd ") && seen.contains(" s1\n") && seen.ends_with("--böse \"x\""), "{seen}");
        assert_eq!(fs::read_dir(d.path().join("s")).unwrap().count(), 0);

        let r = execute(&task(Do::Stop), Some(&g), &d.path().join("s"), &|| sh("echo bash: laut >&2; echo =deck-worker= >&2; echo weg >&2; exit 1"));
        assert_eq!((r.code, r.text.as_str()), (1, "weg"));
    }
}
