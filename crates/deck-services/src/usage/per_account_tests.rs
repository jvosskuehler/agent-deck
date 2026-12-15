//! Zwei Konten, zwei Caches: kein Poller liest oder verwirft den Stand des anderen.

use std::sync::Mutex;

use serde_json::json;

use super::*;
use crate::usage::fetch::{HttpReply, Transport, USAGE_URL, UsageHttp};
use crate::usage::shared::{CACHE_FILE, PollLock};
use crate::usage::token::TokenSource;

struct Free;

impl PollLock for Free {
    fn try_lock(&self, _: u32) -> Option<Box<dyn std::any::Any>> {
        Some(Box::new(()))
    }
}

struct OneToken(&'static str, &'static str);

impl TokenSource for OneToken {
    fn tokens(&self, _: bool) -> Result<Vec<String>, String> {
        Ok(vec![self.0.to_string()])
    }

    fn account(&self) -> Option<String> {
        Some(self.1.to_string())
    }
}

/// Antwortet je Token mit einer anderen Auslastung und merkt sich die Abrufe.
#[derive(Default)]
struct ByToken(Mutex<Vec<String>>);

impl UsageHttp for ByToken {
    fn get(&self, url: &str, token: &str) -> Result<HttpReply, Transport> {
        assert_eq!(url, USAGE_URL);
        self.0.lock().unwrap().push(token.to_string());
        let pct = if token == "tok-main" { 81 } else { 7 };
        Ok(HttpReply { status: 200, body: json!({"five_hour": {"utilization": pct}}).to_string(), retry_after: None })
    }
}

fn poller(dir: PathBuf, token: &'static str, mail: &'static str, http: Arc<ByToken>) -> SharedPoller {
    SharedPoller::new(dir, Arc::new(Free), Arc::new(OneToken(token, mail)), http, Arc::new(|| 1000.0), Arc::new(|| 0.0))
}

#[test]
fn every_account_polls_into_its_own_cache_and_the_main_cache_stays_where_the_tray_reads_it() {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().to_path_buf();
    let http = Arc::new(ByToken::default());
    let main = poller(base.clone(), "tok-main", "a@example.org", http.clone());
    let other = poller(cache_dir(&base, "a2"), "tok-a2", "b@example.org", http.clone());

    let (m, o) = (main.get_usage(false), other.get_usage(false));
    assert_eq!(m.data.unwrap()["five_hour"]["utilization"], 81);
    assert_eq!(o.data.unwrap()["five_hour"]["utilization"], 7);
    assert_eq!((m.account.as_deref(), o.account.as_deref()), (Some("a@example.org"), Some("b@example.org")));
    assert!(base.join(CACHE_FILE).is_file(), "Hauptkonto: usage.json direkt im gemeinsamen Ordner");
    assert!(base.join("accounts").join("a2").join(CACHE_FILE).is_file());

    // Beide Caches leben: kein weiterer Abruf, und keiner verwirft den des anderen als
    // „fremdes Konto“.
    assert_eq!(main.get_usage(false).data.unwrap()["five_hour"]["utilization"], 81);
    assert_eq!(other.get_usage(false).data.unwrap()["five_hour"]["utilization"], 7);
    assert_eq!(*http.0.lock().unwrap(), ["tok-main", "tok-a2"]);
}

#[test]
fn the_lock_of_an_account_has_its_own_name_and_only_the_main_account_mixes_in_desktop_tokens() {
    assert_eq!(mutex_name("a2"), "claude_usage_poller_v1_a2");
    assert_ne!(mutex_name("a2"), MUTEX_NAME);
    let files = TokenFiles::account_in(PathBuf::from("Z:/fehlt/.credentials.json"), PathBuf::from("Z:/fehlt/.claude.json"));
    assert_eq!((files.desktop)(), Ok(Vec::new()), "kein Token von Claude Desktop für ein weiteres Konto");
    assert!((files.cli)().is_err());
}
