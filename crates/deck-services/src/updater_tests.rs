use std::sync::Mutex;

use serde_json::json;

use super::*;

const T0: f64 = 1_000_000.0;
const DUE: f64 = T0 + update::FIRST_CHECK_S;

#[derive(Default)]
struct FakeGithub {
    release: Mutex<Option<Value>>,
    offline: AtomicBool,
    short: AtomicBool,
    downloads: Mutex<Vec<String>>,
}

impl FakeGithub {
    fn with(tag: &str) -> Arc<FakeGithub> {
        let g = Arc::new(FakeGithub::default());
        g.publish(tag);
        g
    }

    fn publish(&self, tag: &str) {
        let v = tag.trim_start_matches('v');
        *self.release.lock().unwrap() = Some(json!({
            "tag_name": tag,
            "assets": [
                {"name": format!("agent-deck-{v}-win-x64.zip"), "size": 10, "browser_download_url": format!("https://github.com/o/r/releases/download/{tag}/agent-deck-{v}-win-x64.zip")},
                {"name": "install.ps1", "size": 10, "browser_download_url": format!("https://github.com/o/r/releases/download/{tag}/install.ps1")}
            ]
        }));
    }
}

impl ReleaseSource for FakeGithub {
    fn latest(&self, _repo: &str) -> Result<Value, String> {
        if self.offline.load(Ordering::Relaxed) {
            return Err("Netz: offline".into());
        }
        self.release.lock().unwrap().clone().ok_or_else(|| "HTTP 404".into())
    }

    fn download(&self, url: &str, dest: &Path) -> Result<u64, String> {
        self.downloads.lock().unwrap().push(url.rsplit('/').next().unwrap().to_string());
        let bytes: &[u8] = if self.short.load(Ordering::Relaxed) { b"12345" } else { b"0123456789" };
        std::fs::write(dest, bytes).unwrap();
        Ok(bytes.len() as u64)
    }
}

#[derive(Default)]
struct FakeLauncher {
    runs: Mutex<Vec<(PathBuf, PathBuf)>>,
}

impl Launcher for FakeLauncher {
    fn run(&self, script: &Path, zip: &Path, _log: &Path) -> Result<(), String> {
        self.runs.lock().unwrap().push((script.to_path_buf(), zip.to_path_buf()));
        Ok(())
    }
}

struct Rig {
    dir: tempfile::TempDir,
    github: Arc<FakeGithub>,
    launcher: Arc<FakeLauncher>,
}

impl Rig {
    fn new(tag: &str) -> Rig {
        Rig { dir: tempfile::tempdir().unwrap(), github: FakeGithub::with(tag), launcher: Arc::default() }
    }

    /// Ein Deck dieser Version, gestartet um `T0`.
    fn deck(&self, version: &str) -> (Updater, Option<UpdateEvent>) {
        let u = Updater::new(self.github.clone(), self.launcher.clone(), version, self.dir.path());
        let settled = u.settle(T0);
        (u, settled)
    }

    fn runs(&self) -> usize {
        self.launcher.runs.lock().unwrap().len()
    }
}

#[test]
fn nothing_happens_before_the_first_look_after_start() {
    let rig = Rig::new("v0.4.0");
    let (u, _) = rig.deck("0.3.1");
    u.set_gate(true, false);
    assert!(u.tick(DUE - 1.0).is_empty());
    assert!(rig.github.downloads.lock().unwrap().is_empty());
}

#[test]
fn a_newer_release_is_loaded_and_installed_once_no_agent_works() {
    let rig = Rig::new("v0.4.0");
    let (u, _) = rig.deck("0.3.1");
    u.set_gate(true, true);
    assert_eq!(u.tick(DUE), vec![UpdateEvent::Downloaded { tag: "v0.4.0".into() }]);
    assert_eq!(*rig.github.downloads.lock().unwrap(), ["agent-deck-0.4.0-win-x64.zip", "install.ps1"]);
    assert!(u.tick(DUE + 30.0).is_empty(), "ein Agent arbeitet: warten");
    assert_eq!(rig.runs(), 0);

    u.set_gate(true, false);
    assert_eq!(u.tick(DUE + 60.0), vec![UpdateEvent::Installing { tag: "v0.4.0".into() }]);
    let (script, zip) = rig.launcher.runs.lock().unwrap()[0].clone();
    assert!(script.ends_with("update/v0.4.0/install.ps1"));
    assert!(zip.ends_with("update/v0.4.0/agent-deck-0.4.0-win-x64.zip"));
}

#[test]
fn the_same_version_is_left_alone() {
    let rig = Rig::new("v0.4.0");
    let (u, _) = rig.deck("0.4.0");
    u.set_gate(true, false);
    assert_eq!(u.tick(DUE), vec![UpdateEvent::UpToDate { tag: "v0.4.0".into() }]);
    assert!(u.tick(DUE + update::CHECK_EVERY_S).is_empty(), "„aktuell“ steht nur einmal im Log");
    assert_eq!(rig.runs(), 0);
}

#[test]
fn switched_off_it_neither_looks_nor_installs() {
    let rig = Rig::new("v0.4.0");
    let (u, _) = rig.deck("0.3.1");
    u.set_gate(false, false);
    assert!(u.tick(DUE).is_empty());
    assert!(rig.github.downloads.lock().unwrap().is_empty());
}

#[test]
fn offline_it_tries_again_within_the_hour() {
    let rig = Rig::new("v0.4.0");
    rig.github.offline.store(true, Ordering::Relaxed);
    let (u, _) = rig.deck("0.3.1");
    u.set_gate(true, false);
    assert!(matches!(u.tick(DUE)[..], [UpdateEvent::Failed { step: "check", .. }]));
    assert!(u.tick(DUE + 60.0).is_empty());
    rig.github.offline.store(false, Ordering::Relaxed);
    assert_eq!(u.tick(DUE + update::RETRY_S), vec![UpdateEvent::Downloaded { tag: "v0.4.0".into() }]);
}

#[test]
fn a_truncated_download_is_never_installed() {
    let rig = Rig::new("v0.4.0");
    rig.github.short.store(true, Ordering::Relaxed);
    let (u, _) = rig.deck("0.3.1");
    u.set_gate(true, false);
    assert!(matches!(u.tick(DUE)[..], [UpdateEvent::Failed { step: "download", .. }]));
    assert!(u.tick(DUE + 60.0).is_empty());
    assert_eq!(rig.runs(), 0);
}

#[test]
fn after_a_good_install_the_new_deck_reports_it_and_clears_the_download() {
    let rig = Rig::new("v0.4.0");
    let (u, _) = rig.deck("0.3.1");
    u.set_gate(true, false);
    u.tick(DUE);
    u.tick(DUE + 1.0);
    assert!(rig.dir.path().join("update").exists());

    let (_, settled) = rig.deck("0.4.0");
    assert_eq!(settled, Some(UpdateEvent::Installed { tag: "v0.4.0".into() }));
    assert!(!rig.dir.path().join("update").exists());
    assert!(!rig.dir.path().join("update.json").exists());
}

#[test]
fn a_failing_installer_is_not_rerun_the_same_day_and_gives_up_after_three_tries() {
    let rig = Rig::new("v0.4.0");
    let mut now = DUE;
    for round in 1..=update::MAX_TRIES {
        let (u, settled) = rig.deck("0.3.1");
        if round > 1 {
            assert_eq!(settled, Some(UpdateEvent::NotInstalled { tag: "v0.4.0".into(), tries: round - 1 }));
        }
        u.set_gate(true, false);
        u.tick(now);
        assert_eq!(u.tick(now + 1.0), vec![UpdateEvent::Installing { tag: "v0.4.0".into() }], "Versuch {round}");
        // Der Installer ist gescheitert, das alte Deck läuft weiter.
        assert!(u.tick(now + 2.0).is_empty());
        let later = u.tick(now + update::CHECK_EVERY_S);
        if round < update::MAX_TRIES {
            assert_eq!(later, vec![], "nicht am selben Tag noch einmal");
        } else {
            assert_eq!(later, vec![UpdateEvent::GaveUp { tag: "v0.4.0".into() }]);
        }
        now += update::TRY_AGAIN_S + 10.0;
    }
    assert_eq!(rig.runs(), update::MAX_TRIES as usize);

    let (u, _) = rig.deck("0.3.1");
    u.set_gate(true, false);
    assert_eq!(u.tick(now), vec![UpdateEvent::GaveUp { tag: "v0.4.0".into() }]);
    assert!(u.tick(now + update::CHECK_EVERY_S).is_empty());

    rig.github.publish("v0.4.1");
    assert_eq!(u.tick(now + 2.0 * update::CHECK_EVERY_S), vec![UpdateEvent::Downloaded { tag: "v0.4.1".into() }]);
}

#[test]
fn the_real_side_never_reaches_github_or_starts_powershell_in_tests() {
    let dir = tempfile::tempdir().unwrap();
    assert!(UreqReleases::new().latest(update::RELEASE_REPO).unwrap_err().contains("gesperrt"));
    let err = PowerShellLauncher.run(&dir.path().join("install.ps1"), &dir.path().join("x.zip"), &dir.path().join("log")).unwrap_err();
    assert!(err.contains("gesperrt"));
}
