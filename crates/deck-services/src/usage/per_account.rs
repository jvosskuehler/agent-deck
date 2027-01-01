//! Nutzung je weiterem Konto des Decks (`deck_core::accounts`): ein eigener Poller mit
//! eigenem Cache und eigener Sperre.
//!
//! Das Hauptkonto bleibt, wie es war: `%LOCALAPPDATA%\claude-usage\usage.json` und der
//! Mutex `claude_usage_poller_v1`, geteilt mit dem Tray-Poller in Python. Jedes weitere
//! Konto bekommt `…\claude-usage\accounts\<id>\usage.json` und einen Mutex mit seiner Id
//! im Namen. Die Regeln (gelernter Takt, Backoff nach 429, Cache trägt sein Konto) sind
//! dieselben, es ist derselbe [`SharedPoller`]. Tokens kommen nur aus dem Ordner des
//! Kontos; das Token von Claude Desktop mischt allein das Hauptkonto bei.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use deck_core::i18n::Lang;

use super::renew::{ClaudeOf, Renewal};
use super::shared::{CACHE_FILE, MUTEX_NAME, NamedMutexAs, SharedPoller, default_dir};
use super::token::{DiskTokens, TokenFiles};
use super::{UsageService, account::TokenAccounts, fetch};
use crate::fsutil::{now_unix, random_unit};

/// Unterordner des gemeinsamen Cache-Ordners für die weiteren Konten.
pub const ACCOUNTS_DIR: &str = "accounts";

/// Cache-Ordner eines Kontos unter `base` (dem Ordner des Hauptkontos).
pub fn cache_dir(base: &Path, id: &str) -> PathBuf {
    base.join(ACCOUNTS_DIR).join(id)
}

/// Die Cache-Datei eines Kontos, auch des Hauptkontos.
pub fn usage_cache(base: &Path, id: &str) -> PathBuf {
    let dir = if id == deck_core::accounts::MAIN { base.to_path_buf() } else { cache_dir(base, id) };
    dir.join(CACHE_FILE)
}

/// Name der Sperre eines Kontos.
pub fn mutex_name(id: &str) -> String {
    format!("{MUTEX_NAME}_{id}")
}

/// Der Dienst für ein weiteres Konto: `credentials` und `claude_json` liegen in dessen
/// Konfigurationsordner.
pub fn system(lang: Lang, id: &str, credentials: PathBuf, claude_json: PathBuf) -> UsageService {
    let http: Arc<dyn fetch::UsageHttp> = Arc::new(fetch::UreqHttp::new());
    let claude = credentials.parent().map_or(ClaudeOf::Main, |dir| ClaudeOf::Dir(dir.to_path_buf()));
    let renewal = Renewal::new(credentials.clone(), Box::new(claude), cache_dir(&default_dir(), id));
    let tokens = DiskTokens::new(TokenFiles::account_in(credentials, claude_json), TokenAccounts::new(http.clone()));
    let poller = SharedPoller::new(
        cache_dir(&default_dir(), id),
        Arc::new(NamedMutexAs(mutex_name(id))),
        Arc::new(tokens),
        http,
        Arc::new(now_unix),
        Arc::new(random_unit),
    );
    UsageService::new(poller, Some(renewal), lang, f64::from(deck_core::config::USAGE_POLL_SECONDS))
}

/// Den Cache eines entfernten Kontos wegräumen (nur dessen eigener Unterordner).
pub fn forget(id: &str) {
    if crate::guard::check("Usage-Cache eines Kontos löschen").is_ok() && deck_core::accounts::valid_id(id) {
        let _ = crate::fsutil::force_remove_dir(&cache_dir(&default_dir(), id));
    }
}

#[cfg(test)]
#[path = "per_account_tests.rs"]
mod tests;
