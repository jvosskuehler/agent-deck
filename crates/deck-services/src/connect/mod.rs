//! „Mit ORPHEUS verbinden“: Anmeldung im Browser, Tokens, Transkription. Das Deck ist
//! dabei ein Partner wie jede Praxissoftware (Client `connect-agent-deck`).
//!
//! | Modul | Was |
//! |---|---|
//! | [`oauth`] | Adressen, PKCE und Antworten der Anmeldung (rechnet nur) |
//! | [`login`] | der lokale Listener, auf den der Browser zurückkommt |
//! | [`http`] | die Anfragen an Keycloak und ORPHEUS |
//! | [`store`] | das Refresh Token auf der Platte, mit dem Windows-Konto verschlüsselt |
//!
//! Ins Log gehören von hier nur Status und Dauer, nie Tokens, Texte oder Adressen mit Query.

pub mod http;
pub mod login;
pub mod oauth;
pub mod store;

use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use deck_core::i18n::Lang;
use http::{ConnectHttp, UreqConnect};
use store::{DpapiStore, TokenStore};

/// So lange vor dem Ablauf wird erneuert.
const EARLY: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub issuer: String,
    pub api: String,
    pub client_id: String,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            issuer: "https://identity.orpheus.idmedizin.de/realms/orpheus".into(),
            api: "https://transcription.orpheus.idmedizin.de".into(),
            client_id: "connect-agent-deck".into(),
        }
    }
}

/// Neue `correlation_id` für ein Diktat.
pub fn dictation_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectError {
    /// Keine Verbindung (mehr): neu anmelden.
    NotConnected,
    /// Anmeldung abgelehnt oder nicht zu Ende gebracht.
    LoginFailed,
    /// Konto darf nicht transkribieren.
    Forbidden,
    TooShort,
    Busy,
    Network,
    Server(u16),
    Local,
}

impl ConnectError {
    /// Stabiler Code fürs Log und die Anzeige.
    pub fn code(self) -> &'static str {
        match self {
            ConnectError::NotConnected => "ORPHEUS_NOT_CONNECTED",
            ConnectError::LoginFailed => "ORPHEUS_LOGIN_FAILED",
            ConnectError::Forbidden => "ORPHEUS_FORBIDDEN",
            ConnectError::TooShort => "ORPHEUS_AUDIO_TOO_SHORT",
            ConnectError::Busy => "ORPHEUS_BUSY",
            ConnectError::Network => "ORPHEUS_UNREACHABLE",
            ConnectError::Server(_) => "ORPHEUS_SERVER_ERROR",
            ConnectError::Local => "ORPHEUS_LOCAL_ERROR",
        }
    }
}

struct Access {
    token: String,
    until: Instant,
}

pub struct Connect {
    config: Config,
    http: Arc<dyn ConnectHttp>,
    store: Arc<dyn TokenStore>,
    access: Mutex<Option<Access>>,
}

impl Connect {
    pub fn system(config: Config, file: PathBuf) -> Connect {
        Connect::new(config, Arc::new(UreqConnect::new()), Arc::new(DpapiStore::new(file)))
    }

    pub fn new(config: Config, http: Arc<dyn ConnectHttp>, store: Arc<dyn TokenStore>) -> Connect {
        Connect { config, http, store, access: Mutex::new(None) }
    }

    pub fn connected(&self) -> bool {
        self.store.load().is_some()
    }

    /// Anmelden: `open` bekommt die Adresse für den Browser. Blockiert, bis der Browser
    /// zurückkommt oder [`login::WAIT`] vorbei ist.
    pub fn login(&self, lang: Lang, open: impl FnOnce(&str)) -> Result<(), ConnectError> {
        let listener = login::Loopback::bind().map_err(|_| ConnectError::Local)?;
        let attempt = oauth::Attempt::new(listener.redirect_uri());
        open(&attempt.authorize_url(&self.config.issuer, &self.config.client_id));
        let code = listener.wait_for_code(&attempt.state, lang).ok_or(ConnectError::LoginFailed)?;
        let form = [
            ("grant_type", "authorization_code"),
            ("client_id", &self.config.client_id),
            ("code", &code),
            ("redirect_uri", &attempt.redirect_uri),
            ("code_verifier", &attempt.verifier),
        ];
        let mut access = self.lock();
        self.take_tokens(&mut access, &form).map(|_| ())
    }

    /// Verbindung beenden: erst widerrufen, dann vergessen. Vergessen wird immer.
    pub fn disconnect(&self) -> Result<(), ConnectError> {
        let mut access = self.lock();
        *access = None;
        let Some(refresh) = self.store.load() else { return Ok(()) };
        let form = [("token", refresh.as_str()), ("token_type_hint", "refresh_token"), ("client_id", &self.config.client_id)];
        let sent = self.http.form(&oauth::revoke_url(&self.config.issuer), &form);
        self.store.clear();
        match sent {
            Ok(r) if r.status < 300 => Ok(()),
            Ok(r) => Err(ConnectError::Server(r.status)),
            Err(e) => Err(e),
        }
    }

    /// Ein gültiges Access Token. Früh gerufen (beim Druck auf die Taste) kostet es nach
    /// dem Stopp keine Zeit mehr.
    pub fn access_token(&self) -> Result<String, ConnectError> {
        let mut access = self.lock();
        if let Some(a) = access.as_ref().filter(|a| a.until > Instant::now()) {
            return Ok(a.token.clone());
        }
        let refresh = self.store.load().ok_or(ConnectError::NotConnected)?;
        let form = [("grant_type", "refresh_token"), ("client_id", self.config.client_id.as_str()), ("refresh_token", &refresh)];
        self.take_tokens(&mut access, &form)
    }

    /// Einen Abschnitt erkennen lassen. `dictation` fasst die Abschnitte eines Diktats zusammen.
    pub fn transcribe(&self, wav: &[u8], language: &str, dictation: &str) -> Result<String, ConnectError> {
        let url = format!("{}/inference/v1/audio/transcriptions", self.config.api);
        let fields = [("model", "orpheus"), ("language", language), ("response_format", "json"), ("correlation_id", dictation)];
        let mut reply = self.http.upload(&url, &self.access_token()?, &fields, wav)?;
        if reply.status == 401 {
            *self.lock() = None;
            reply = self.http.upload(&url, &self.access_token()?, &fields, wav)?;
        }
        match reply.status {
            200 => oauth::text_field(&reply.body, "text").ok_or(ConnectError::Server(200)),
            401 => Err(ConnectError::NotConnected),
            403 => Err(ConnectError::Forbidden),
            422 => Err(ConnectError::TooShort),
            429 => Err(ConnectError::Busy),
            s => Err(ConnectError::Server(s)),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Option<Access>> {
        self.access.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Tokens holen und das neueste Refresh Token sofort sichern. Eine Absage von Keycloak
    /// beendet die Verbindung, ein Netz- oder Serverfehler nicht.
    fn take_tokens(&self, access: &mut Option<Access>, form: &[(&str, &str)]) -> Result<String, ConnectError> {
        let reply = self.http.form(&oauth::token_url(&self.config.issuer), form)?;
        match reply.status {
            200 => {}
            400 | 401 => {
                *access = None;
                self.store.clear();
                return Err(ConnectError::NotConnected);
            }
            s => return Err(ConnectError::Server(s)),
        }
        let t = oauth::tokens(&reply.body).ok_or(ConnectError::Server(200))?;
        self.store.save(&t.refresh).map_err(|_| ConnectError::Local)?;
        *access = Some(Access { token: t.access.clone(), until: Instant::now() + t.expires_in.saturating_sub(EARLY) });
        Ok(t.access)
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
