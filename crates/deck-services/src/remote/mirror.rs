//! Meldungen des Servers auf die Platte: Zustandsdateien in den Zustandsordner des Decks
//! (dort liest sie der Takt wie die der eigenen Hooks), alles andere in den Spiegel.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use deck_core::paths::{atomic_write, load_json, save_json};
use deck_core::remote::proto::STATE_FILES;
use deck_core::remote::{Remote, is_plain_path, localize_state};
use serde_json::Value;

const STAMPS: &str = "stamps.json";
/// Transcripts, die so lange niemand fortschrieb, fallen aus dem Spiegel.
const KEEP: Duration = Duration::from_secs(60 * 24 * 3600);

pub struct Mirror {
    remote: Remote,
    state_dir: PathBuf,
    /// Uhr des Laptops minus Uhr des Servers (s).
    pub clock_offset: f64,
    stamps: BTreeMap<String, String>,
    dirty: bool,
}

fn walk(dir: &Path, f: &mut impl FnMut(&Path, &fs::Metadata)) {
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(m) = e.metadata() else { continue };
        if m.is_dir() { walk(&e.path(), f) } else { f(&e.path(), &m) }
    }
}

/// Hat der Nutzer die Antwort hier schon gelesen, macht dieselbe Meldung sie nicht wieder
/// ungelesen: der Server schickt sie noch einmal, etwa nach einem Kontowechsel.
fn keep_read(new: &mut Value, here: Option<Value>) {
    let Some(here) = here else { return };
    let (status, ts) = (|v: &Value| v["status"].as_str().map(String::from), |v: &Value| v["ts"].as_f64());
    let read = status(&here).as_deref() == Some("idle") && ts(&here) >= ts(new);
    if read && status(new).as_deref() == Some("done") {
        new["status"] = "idle".into();
        new["ts"] = here["ts"].clone();
    }
}

impl Mirror {
    pub fn open(remote: &Remote, state_dir: &Path) -> Mirror {
        let stamps = match load_json(&Path::new(&remote.mirror).join(STAMPS)) {
            Some(Value::Object(m)) => m.into_iter().filter_map(|(k, v)| Some((k, v.as_str()?.to_string()))).collect(),
            _ => BTreeMap::new(),
        };
        for dir in [&remote.home, &remote.repos_root] {
            let _ = fs::create_dir_all(remote.to_windows(dir));
        }
        let old = SystemTime::now() - KEEP;
        walk(Path::new(&remote.projects_dir()), &mut |p, m| {
            if m.modified().is_ok_and(|t| t < old) {
                let _ = fs::remove_file(p);
            }
        });
        Mirror { remote: remote.clone(), state_dir: state_dir.to_path_buf(), clock_offset: 0.0, stamps, dirty: false }
    }

    pub fn stamps(&self) -> BTreeMap<String, String> {
        self.stamps.clone()
    }

    /// Länge jedes gespiegelten Transcripts, nach Linux-Pfad.
    pub fn logs(&self) -> BTreeMap<String, u64> {
        let mut out = BTreeMap::new();
        walk(Path::new(&self.remote.projects_dir()), &mut |p, m| {
            if let Some(l) = self.remote.to_linux(&p.to_string_lossy()) {
                out.insert(l, m.len());
            }
        });
        out
    }

    pub fn forget(&mut self, name: &str) {
        let prefix = format!("{name}/");
        let before = self.stamps.len();
        self.stamps.retain(|k, _| !k.starts_with(&prefix));
        self.dirty |= self.stamps.len() != before;
    }

    pub fn save(&mut self) {
        if std::mem::take(&mut self.dirty) {
            let v = self.stamps.iter().map(|(k, v)| (k.clone(), Value::from(v.clone()))).collect();
            let _ = save_json(&Path::new(&self.remote.mirror).join(STAMPS), &Value::Object(v));
        }
    }

    /// Eine Zustandsdatei der Sitzung `name` für `slot`.
    pub fn state(&mut self, name: &str, slot: &str, file: &str, stamp: &str, text: &str) {
        if !STATE_FILES.contains(&file) {
            return;
        }
        let path = self.state_dir.join(format!("{slot}.{file}"));
        let done = match file {
            "json" | "live.json" => match localize_state(text, slot, &self.remote, self.clock_offset) {
                Some(mut v) => {
                    keep_read(&mut v, load_json(&path));
                    // Den Ordner des Agenten muss es im Spiegel geben, sonst gilt er als verschwunden.
                    if let Some(cwd) = v.get("cwd").and_then(Value::as_str).filter(|c| self.remote.to_linux(c).is_some()) {
                        let _ = fs::create_dir_all(cwd);
                    }
                    save_json(&path, &v)
                }
                None => return,
            },
            _ => atomic_write(&path, text.as_bytes()),
        };
        if done.is_ok() {
            self.stamps.insert(format!("{name}/{file}"), stamp.to_string());
            self.dirty = true;
        }
    }

    pub fn gone(&mut self, name: &str, slot: Option<&str>, file: &str) {
        if let Some(slot) = slot.filter(|_| STATE_FILES.contains(&file)) {
            let _ = fs::remove_file(self.state_dir.join(format!("{slot}.{file}")));
        }
        self.dirty |= self.stamps.remove(&format!("{name}/{file}")).is_some();
    }

    /// Neue Zeilen eines Transcripts. `false`: sie passen nicht an das Ende der Datei hier;
    /// dann hilft nur eine neue Verbindung, die mit dem echten Stand beginnt.
    pub fn log(&self, path: &str, off: u64, text: &str) -> bool {
        let claude = format!("{}/.claude/projects/", self.remote.home);
        if !is_plain_path(path) || !path.starts_with(&claude) || !path.ends_with(".jsonl") {
            return true;
        }
        let file = PathBuf::from(self.remote.to_windows(path));
        let _ = file.parent().map(fs::create_dir_all);
        let len = fs::metadata(&file).map_or(0, |m| m.len());
        if off != 0 && off != len {
            return false;
        }
        let f = fs::OpenOptions::new().create(true).write(true).append(off != 0).truncate(off == 0).open(&file);
        f.and_then(|mut f| f.write_all(text.as_bytes())).is_ok()
    }

    /// `HEAD` des Repos `dir`; leer = dort ist keins mehr.
    pub fn head(&self, dir: &str, head: &str) {
        if !is_plain_path(dir) {
            return;
        }
        let git = PathBuf::from(self.remote.to_windows(dir)).join(".git");
        if head.is_empty() {
            let _ = fs::remove_file(git.join("HEAD"));
            let _ = fs::remove_dir(git);
        } else if fs::create_dir_all(&git).is_ok() {
            let _ = atomic_write(&git.join("HEAD"), head.as_bytes());
        }
    }

    /// Die Repos unter `root`: für jedes ein Ordner mit `.git`, damit Menüs sie finden.
    pub fn repos(&self, root: &str, dirs: &[String]) {
        if !is_plain_path(root) {
            return;
        }
        let local = PathBuf::from(self.remote.to_windows(root));
        for d in dirs.iter().filter(|d| !d.contains('/') && is_plain_path(&format!("/{d}"))) {
            let _ = fs::create_dir_all(PathBuf::from(self.remote.to_windows(&format!("{root}/{d}"))).join(".git"));
        }
        for e in fs::read_dir(&local).into_iter().flatten().flatten() {
            let known = self.remote.to_linux(&e.path().to_string_lossy()).is_some_and(|l| dirs.iter().any(|d| l == format!("{root}/{d}")));
            if !known {
                self.head(&self.remote.to_linux(&e.path().to_string_lossy()).unwrap_or_default(), "");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use deck_core::remote::host::Host;

    fn setup() -> (tempfile::TempDir, Remote, Mirror) {
        let d = tempfile::tempdir().unwrap();
        let mirror = d.path().join("remote").join("box").to_string_lossy().into_owned();
        let r = Remote { host: Host::parse("box").unwrap(), home: "/home/dev".into(), repos_root: "/home/dev/repos".into(), mirror, remote_control: false };
        fs::create_dir_all(d.path().join("state")).unwrap();
        let m = Mirror::open(&r, &d.path().join("state"));
        (d, r, m)
    }

    #[test]
    fn a_state_lands_under_the_decks_slot_and_is_remembered_across_restarts() {
        let (d, r, mut m) = setup();
        m.state("n1", "B2", "json", "s1", r#"{"slot":"A1","status":"done","ts":5,"cwd":"/home/dev/repos/api"}"#);
        m.state("n1", "B2", "../böse", "s1", "x");
        m.save();
        let v = load_json(&d.path().join("state").join("B2.json")).unwrap();
        assert_eq!((v["slot"].as_str(), v["cwd"].as_str()), (Some("B2"), Some(r.to_windows("/home/dev/repos/api").as_str())));
        assert!(Path::new(v["cwd"].as_str().unwrap()).is_dir());
        let mut again = Mirror::open(&r, &d.path().join("state"));
        assert_eq!(again.stamps().into_iter().collect::<Vec<_>>(), [("n1/json".to_string(), "s1".to_string())]);
        again.gone("n1", Some("B2"), "json");
        assert!(again.stamps().is_empty() && !d.path().join("state").join("B2.json").exists());
    }

    #[test]
    fn an_answer_read_here_stays_read_when_the_same_report_comes_again() {
        let (d, _, mut m) = setup();
        let status = || load_json(&d.path().join("state").join("B2.json")).unwrap()["status"].as_str().unwrap().to_string();
        let report = |ts: u32| format!(r#"{{"slot":"A1","status":"done","ts":{ts},"session_id":"neu"}}"#);
        m.state("n1", "B2", "json", "s1", &report(5));
        assert_eq!(status(), "done");
        deck_core::slot_state::write_state(&d.path().join("state"), "B2", "idle", 7.0).unwrap();
        m.state("n1", "B2", "json", "s2", &report(5));
        assert_eq!(status(), "idle");
        m.state("n1", "B2", "json", "s3", &report(9));
        assert_eq!(status(), "done", "eine neue Antwort ist ungelesen");
    }

    #[test]
    fn a_transcript_grows_only_at_its_end_and_only_inside_the_mirror() {
        let (d, r, m) = setup();
        let p = "/home/dev/.claude/projects/-x/a.jsonl";
        assert!(m.log(p, 0, "eins\n") && m.log(p, 5, "zwei\n"));
        assert_eq!(fs::read_to_string(r.to_windows(p)).unwrap(), "eins\nzwei\n");
        assert_eq!(m.logs().get(p), Some(&10));
        assert!(!m.log(p, 7, "x\n"), "Lücke oder Überlappung: neu verbinden");
        assert!(m.log(p, 0, "neu\n"));
        assert_eq!(fs::read_to_string(r.to_windows(p)).unwrap(), "neu\n");
        for evil in ["/home/dev/.claude/projects/../../../x.jsonl", "/etc/a.jsonl", "/home/dev/.claude/projects/a.exe"] {
            m.log(evil, 0, "x\n");
        }
        assert!(!d.path().join("remote").join("box").join("etc").exists());
    }

    #[test]
    fn repos_and_branches_appear_and_disappear() {
        let (_d, r, m) = setup();
        m.repos("/home/dev/repos", &["api".into(), "ui".into()]);
        m.head("/home/dev/repos/api", "ref: refs/heads/main\n");
        let names = || deck_core::start_folders::repos_in(Path::new(&r.to_windows("/home/dev/repos"))).len();
        assert_eq!(names(), 2);
        m.repos("/home/dev/repos", &["ui".into()]);
        assert_eq!(names(), 1);
    }
}
