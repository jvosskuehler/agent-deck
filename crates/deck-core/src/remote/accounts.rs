//! Die Claude-Konten des Laptops auf einem Server.
//!
//! Der Server führt keine eigene Liste: das Deck schickt ihm seine ([`ServerAccount`]), er
//! legt je Konto einen Ordner an und meldet, wo angemeldet ist ([`AccountLogin`]).
//! Anmeldedaten reisen nie. Dass auf dem Server dasselbe Konto angemeldet ist, sagt
//! [`Owner`] (Konto und Organisation), nicht die Id: „a2“ heißt auf jedem Laptop ein anderes.
//!
//! Darum heißt auch der Ordner nach dem Besitzer ([`ServerAccount::key`]). Zwei Laptops
//! teilen sich so eine Anmeldung, und ein Konto, unter dem sich jemand neu anmeldet, landet
//! nie in der Anmeldung des vorigen.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::probe::Login;
use crate::accounts::MAIN;
use crate::claude::session_copy::Owner;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ServerAccount {
    pub id: String,
    pub label: String,
    /// `None` = auf dem Laptop nicht angemeldet: dann ist unbekannt, wer es sein soll.
    #[serde(default)]
    pub owner: Option<Owner>,
    /// Für die Anmeldeseite, damit dort gleich das richtige Konto steht.
    #[serde(default)]
    pub mail: Option<String>,
    /// Das einzige Konto des Laptops: dann gilt auch jeder andere, der in `~/.claude`
    /// angemeldet ist.
    #[serde(default)]
    pub only: bool,
}

impl ServerAccount {
    pub fn is_main(&self) -> bool {
        self.id == MAIN
    }

    /// Name des Ordners auf dem Server; `None` ohne Besitzer oder bei unbrauchbaren Angaben.
    pub fn key(&self) -> Option<String> {
        let o = self.owner.as_ref()?;
        let plain = |s: &str| !s.is_empty() && s.len() <= 40 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
        (plain(&o.account) && plain(&o.org)).then(|| format!("{}_{}", o.account, o.org))
    }
}

/// Wo ein Konto auf dem Server liegt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    /// `~/.claude`, wie jemand dort ohne Deck arbeitet.
    Home,
    /// Ein eigener Ordner ([`ServerAccount::key`]).
    Own(String),
}

/// `home`: wer in `~/.claude` angemeldet ist. `own_signed_in`: im eigenen Ordner liegt schon
/// eine Anmeldung. Eine fremde Anmeldung in `~/.claude` bleibt unberührt; das Hauptkonto
/// bekommt dann einen eigenen Ordner wie die anderen.
pub fn place(a: &ServerAccount, home: Option<&Owner>, own_signed_in: bool) -> Option<Place> {
    let Some(key) = a.key() else { return a.is_main().then_some(Place::Home) };
    if a.only && !own_signed_in {
        return Some(Place::Home);
    }
    if home.is_some() && home == a.owner.as_ref() {
        return Some(Place::Home);
    }
    if a.is_main() && home.is_none() && !own_signed_in {
        return Some(Place::Home);
    }
    Some(Place::Own(key))
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum LoginState {
    SignedIn,
    #[default]
    Missing,
    Expired,
    /// In seinem Ordner ist jemand anders angemeldet.
    Other,
    /// Auf dem Laptop nicht angemeldet: erst dort, dann auf dem Server.
    NotHere,
}

impl LoginState {
    /// `found`: wer laut `.claude.json` angemeldet ist, `login`: was Claude dazu sagt.
    /// Ohne Angaben dazu, wer angemeldet ist (Zugang per Schlüssel), zählt nur `login`.
    pub fn of(a: &ServerAccount, found: Option<&Owner>, login: &Login, now: f64) -> LoginState {
        if a.key().is_none() && !a.is_main() {
            return LoginState::NotHere;
        }
        if login.until.is_some_and(|u| u <= now) {
            return LoginState::Expired;
        }
        if !login.ok {
            return LoginState::Missing;
        }
        match (&a.owner, found) {
            (Some(want), Some(is)) if want != is && !a.only => LoginState::Other,
            _ => LoginState::SignedIn,
        }
    }

    pub fn needs_login(self) -> bool {
        matches!(self, LoginState::Missing | LoginState::Expired | LoginState::Other)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AccountLogin {
    pub id: String,
    pub state: LoginState,
    /// Bis wann (Unix-Sekunden), soweit Claude es sagt.
    #[serde(default)]
    pub until: Option<f64>,
}

/// So lange (s) vor dem Ablauf lässt sich eine Anmeldung schon erneuern.
pub const RENEW_BEFORE_S: f64 = 7.0 * 86_400.0;

impl AccountLogin {
    /// Führt der Knopf „Anmelden“ durch dieses Konto?
    pub fn wants_login(&self, now: f64) -> bool {
        self.state.needs_login() || self.state == LoginState::SignedIn && self.until.is_some_and(|u| u - now < RENEW_BEFORE_S)
    }
}

/// Was `deck-server login` bekommt.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LoginSpec {
    /// Kennung des Decks.
    pub deck: String,
    pub accounts: Vec<ServerAccount>,
    #[serde(default)]
    pub english: bool,
    /// Kennung dieses Durchgangs: darunter holt der Laptop die Anmeldeseiten ab.
    #[serde(default)]
    pub run: String,
}

/// Zeile, mit der `deck-server login-pages` eine Anmeldeseite weitergibt.
pub const PAGE_MARK: &str = "agentdeck:page=";
/// Darin steht, wohin Claude die Adresse der Anmeldeseite schreiben soll.
pub const ENV_PAGES: &str = "AGENT_DECK_LOGIN_PAGES";

/// Auftrag an `deck-remote login`: das Programm auf dem Server und seine Angaben.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LoginCall {
    pub program: String,
    pub login: LoginSpec,
}

/// Der Port auf dem Server, auf dem `claude` die Rückkehr aus dem Browser erwartet. `None` =
/// keine Anmeldeseite von Claude: die Adresse kommt vom Server, und der Laptop öffnet nichts
/// anderes.
pub fn login_page_port(url: &str) -> Option<u16> {
    let (host, rest) = url.strip_prefix("https://")?.split_once('/')?;
    let known = ["claude.ai", "claude.com", "anthropic.com"].iter().any(|d| host == *d || host.strip_suffix(d).is_some_and(|h| h.ends_with('.')));
    if !known || !host.chars().all(|c| c.is_ascii_alphanumeric() || ".-".contains(c)) || url.chars().any(|c| c.is_whitespace() || c.is_control() || "\"'<>\\^`|".contains(c)) {
        return None;
    }
    let back = rest.split(['?', '&']).find_map(|p| p.strip_prefix("redirect_uri="))?;
    let back = back.replace("%3A", ":").replace("%3a", ":").replace("%2F", "/").replace("%2f", "/");
    let port: u16 = back.strip_prefix("http://localhost:")?.split('/').next()?.parse().ok()?;
    (port >= 1024).then_some(port)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn owner(a: &str) -> Owner {
        Owner { account: a.into(), org: "org".into() }
    }

    fn acc(id: &str, o: Option<&str>) -> ServerAccount {
        ServerAccount { id: id.into(), label: id.into(), owner: o.map(owner), ..Default::default() }
    }

    #[test]
    fn an_existing_sign_in_keeps_its_place_whatever_the_laptop_calls_the_account() {
        let home = owner("b");
        assert_eq!(place(&acc("a2", Some("b")), Some(&home), false), Some(Place::Home));
        assert_eq!(place(&acc(MAIN, Some("a")), Some(&home), false), Some(Place::Own("a_org".into())), "die fremde Anmeldung bleibt unberührt");
        assert_eq!(place(&acc(MAIN, Some("a")), None, false), Some(Place::Home));
        assert_eq!(place(&acc(MAIN, Some("a")), None, true), Some(Place::Own("a_org".into())), "eine vorhandene Anmeldung zählt");
        assert_eq!(place(&acc("a2", Some("b")), None, false), Some(Place::Own("b_org".into())));
    }

    #[test]
    fn the_only_account_runs_as_whoever_is_signed_in_there() {
        let a = ServerAccount { only: true, ..acc(MAIN, Some("a")) };
        let (home, ok) = (owner("b"), Login { ok: true, until: None });
        assert_eq!(place(&a, Some(&home), false), Some(Place::Home));
        assert_eq!(LoginState::of(&a, Some(&home), &ok, 0.0), LoginState::SignedIn);
        assert_eq!(place(&a, Some(&home), true), Some(Place::Own("a_org".into())), "die Anmeldung aus der Zeit mehrerer Konten bleibt");
    }

    #[test]
    fn an_account_nobody_is_signed_in_to_here_has_no_place_there_except_the_main_one() {
        assert_eq!(place(&acc("a2", None), None, false), None);
        assert_eq!(place(&acc(MAIN, None), Some(&owner("x")), false), Some(Place::Home));
        let odd = ServerAccount { owner: Some(Owner { account: "../..".into(), org: "o".into() }), ..acc("a2", None) };
        assert_eq!(place(&odd, None, false), None);
    }

    #[test]
    fn the_state_tells_missing_expired_and_somebody_else_apart() {
        let (a, now) = (acc("a2", Some("b")), 100.0);
        let l = |ok, until| Login { ok, until };
        let state = |found: Option<Owner>, login: Login| LoginState::of(&a, found.as_ref(), &login, now);
        assert_eq!(state(Some(owner("b")), l(true, Some(200.0))), LoginState::SignedIn);
        assert_eq!(state(Some(owner("b")), l(false, Some(50.0))), LoginState::Expired);
        assert_eq!(state(None, l(false, None)), LoginState::Missing);
        assert_eq!(state(Some(owner("c")), l(true, None)), LoginState::Other);
        assert_eq!(state(None, l(true, None)), LoginState::SignedIn, "Zugang per Schlüssel nennt niemanden");
        assert_eq!(LoginState::of(&acc("a2", None), None, &l(true, None), now), LoginState::NotHere);
    }

    #[test]
    fn only_a_sign_in_page_of_claude_is_opened() {
        let page = |h: &str, r: &str| format!("https://{h}/cai/oauth/authorize?code=true&redirect_uri={r}&state=x");
        let back = "http%3A%2F%2Flocalhost%3A36691%2Fcallback";
        assert_eq!(login_page_port(&page("claude.com", back)), Some(36691));
        assert_eq!(login_page_port(&page("platform.claude.com", back)), Some(36691));
        for bad in [page("evil.example", back), page("claude.com.evil.example", back), page("notclaude.com", back), page("claude.com", "http%3A%2F%2Fevil%3A80%2F"), page("claude.com", "http%3A%2F%2Flocalhost%3A22%2F"), page("claude.com", back).replace("https", "file"), page("x@claude.com", back), format!("{} & calc", page("claude.com", back))] {
            assert_eq!(login_page_port(&bad), None, "{bad}");
        }
    }
}
