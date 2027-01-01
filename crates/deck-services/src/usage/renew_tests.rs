//! Wann die Anmeldung erneuert wird und wann nicht. Statt `claude` schreibt eine Attrappe
//! die Datei neu.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use serde_json::json;

use super::*;

const NOW: f64 = 1_800_000_000.0;
const HOUR: f64 = 3600.0;

fn write(path: &Path, access: f64, refresh: f64) {
    let data = json!({"claudeAiOauth": {"accessToken": "a", "refreshToken": "r",
                      "expiresAt": access * 1000.0, "refreshTokenExpiresAt": refresh * 1000.0}});
    std::fs::write(path, data.to_string()).unwrap();
}

struct Fake {
    path: PathBuf,
    works: AtomicBool,
    calls: AtomicU32,
}

impl Renewer for Arc<Fake> {
    fn renew(&self) -> Result<(), String> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if self.works.load(Ordering::SeqCst) {
            write(&self.path, NOW + 8.0 * HOUR, NOW + 500.0 * HOUR);
        }
        Ok(())
    }
}

fn rig(access: f64, refresh: f64, works: bool) -> (tempfile::TempDir, Renewal, Arc<Fake>) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(".credentials.json");
    write(&path, access, refresh);
    let fake = Arc::new(Fake { path: path.clone(), works: AtomicBool::new(works), calls: AtomicU32::new(0) });
    let renewal = Renewal::new(path, Box::new(fake.clone()), dir.path().to_path_buf());
    (dir, renewal, fake)
}

fn calls(f: &Fake) -> u32 {
    f.calls.load(Ordering::SeqCst)
}

fn log(dir: &tempfile::TempDir) -> String {
    std::fs::read_to_string(dir.path().join(LOG_FILE)).unwrap_or_default()
}

#[test]
fn an_expired_token_is_renewed_once_while_the_sign_in_still_holds() {
    let (dir, renewal, fake) = rig(NOW - 1.0, NOW + 500.0 * HOUR, true);
    assert_eq!(renewal.login(NOW), Login::Expired);
    renewal.ensure(&|| NOW, false);
    renewal.ensure(&|| NOW, false);
    assert_eq!((calls(&fake), renewal.login(NOW)), (1, Login::Valid));
    assert!(log(&dir).contains("Anmeldung erneuert"));
}

#[test]
fn a_valid_token_and_an_ended_sign_in_never_start_claude() {
    for (access, refresh) in [(NOW + 60.0, NOW + HOUR), (NOW - HOUR, NOW - 1.0)] {
        let (_dir, renewal, fake) = rig(access, refresh, true);
        renewal.ensure(&|| NOW, true);
        assert_eq!(calls(&fake), 0);
    }
}

#[test]
fn a_failure_waits_longer_each_time_and_is_logged_once() {
    let (dir, renewal, fake) = rig(NOW - 1.0, NOW + 500.0 * HOUR, false);
    renewal.ensure(&|| NOW, false);
    renewal.ensure(&|| NOW + 59.0, false);
    assert_eq!(calls(&fake), 1, "erst nach einer Minute wieder");
    renewal.ensure(&|| NOW + 61.0, false);
    renewal.ensure(&|| NOW + 61.0 + 299.0, false);
    assert_eq!(calls(&fake), 2, "dann nach fünf");
    assert_eq!(log(&dir).matches("USAGE_RENEW_FAILED").count(), 1);

    fake.works.store(true, Ordering::SeqCst);
    renewal.ensure(&|| NOW + 62.0, true);
    assert_eq!(calls(&fake), 3, "ein Klick wartet nicht");
    assert!(log(&dir).contains("Anmeldung erneuert (nach 2 Fehlschlägen)"));
}

#[test]
fn a_missing_or_unknown_file_counts_as_not_signed_in() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Arc::new(Fake { path: dir.path().join("x"), works: AtomicBool::new(true), calls: AtomicU32::new(0) });
    let renewal = Renewal::new(dir.path().join("fehlt.json"), Box::new(fake.clone()), dir.path().to_path_buf());
    renewal.ensure(&|| NOW, true);
    assert_eq!((calls(&fake), renewal.login(NOW)), (0, Login::Gone));
    assert_eq!(login_of(&json!([1]), NOW), Login::Gone);
}

#[test]
fn tests_can_never_start_the_real_claude() {
    assert!(ClaudeOf::Main.renew().unwrap_err().contains("gesperrt"));
}
