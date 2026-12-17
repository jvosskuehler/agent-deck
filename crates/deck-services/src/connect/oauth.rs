//! Authorization Code mit PKCE (S256), so wie die Anleitung von Connect es verlangt.

use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::Value;
use sha2::{Digest, Sha256};

pub fn token_url(issuer: &str) -> String {
    format!("{issuer}/protocol/openid-connect/token")
}

pub fn revoke_url(issuer: &str) -> String {
    format!("{issuer}/protocol/openid-connect/revoke")
}

/// Ein Anmeldeversuch mit seinen Zufallswerten.
pub struct Attempt {
    pub state: String,
    pub verifier: String,
    pub redirect_uri: String,
}

impl Attempt {
    pub fn new(redirect_uri: String) -> Attempt {
        let random = || uuid::Uuid::new_v4().simple().to_string();
        Attempt { state: random(), verifier: format!("{}{}", random(), random()), redirect_uri }
    }

    pub fn authorize_url(&self, issuer: &str, client_id: &str) -> String {
        let query = [
            ("response_type", "code"),
            ("client_id", client_id),
            ("redirect_uri", &self.redirect_uri),
            ("scope", "openid offline_access"),
            ("state", &self.state),
            ("code_challenge", &challenge(&self.verifier)),
            ("code_challenge_method", "S256"),
        ];
        format!("{issuer}/protocol/openid-connect/auth?{}", encode(&query))
    }
}

pub fn challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

/// `application/x-www-form-urlencoded`, zugleich als Query brauchbar.
pub fn encode(pairs: &[(&str, &str)]) -> String {
    pairs.iter().map(|(k, v)| format!("{}={}", escape(k), escape(v))).collect::<Vec<_>>().join("&")
}

fn escape(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = (b[i] == b'%').then(|| s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())).flatten();
        match hex {
            Some(v) => {
                out.push(v);
                i += 3;
            }
            None => {
                out.push(if b[i] == b'+' { b' ' } else { b[i] });
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Was der Browser auf `GET /?…` mitbringt.
#[derive(Debug, PartialEq, Eq)]
pub enum Callback {
    Code(String),
    /// Abgelehnt oder fremder `state`.
    Refused,
    /// Keine Antwort der Anmeldung (Favicon und Ähnliches).
    Other,
}

pub fn callback(request_line: &str, state: &str) -> Callback {
    let Some(query) = request_line.strip_prefix("GET ").and_then(|r| r.split(' ').next()).and_then(|p| p.split_once('?')).map(|(_, q)| q)
    else {
        return Callback::Other;
    };
    let get = |key: &str| query.split('&').filter_map(|p| p.split_once('=')).find(|(k, _)| *k == key).map(|(_, v)| unescape(v));
    match (get("state"), get("code"), get("error")) {
        (None, None, None) => Callback::Other,
        (Some(s), Some(code), None) if s == state => Callback::Code(code),
        _ => Callback::Refused,
    }
}

pub struct Tokens {
    pub access: String,
    pub refresh: String,
    pub expires_in: Duration,
}

pub fn tokens(body: &str) -> Option<Tokens> {
    let v: Value = serde_json::from_str(body).ok()?;
    let text = |k: &str| v.get(k).and_then(Value::as_str).filter(|s| !s.is_empty()).map(String::from);
    Some(Tokens {
        access: text("access_token")?,
        refresh: text("refresh_token")?,
        expires_in: Duration::from_secs(v.get("expires_in").and_then(Value::as_u64).unwrap_or(60)),
    })
}

pub fn text_field(body: &str, key: &str) -> Option<String> {
    serde_json::from_str::<Value>(body).ok()?.get(key)?.as_str().map(String::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_challenge_matches_the_example_of_rfc_7636() {
        assert_eq!(challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
    }

    #[test]
    fn the_login_address_carries_everything_connect_asks_for() {
        let a = Attempt::new("http://127.0.0.1:53817".into());
        let url = a.authorize_url("https://id/realms/orpheus", "connect-agent-deck");
        assert!(url.starts_with("https://id/realms/orpheus/protocol/openid-connect/auth?response_type=code&client_id=connect-agent-deck"));
        assert!(url.contains("redirect_uri=http%3A%2F%2F127.0.0.1%3A53817") && url.contains("scope=openid%20offline_access"));
        assert!(url.contains("code_challenge_method=S256") && !url.contains(&a.verifier));
        assert!((43..=128).contains(&a.verifier.len()));
        assert_ne!(a.state, Attempt::new(String::new()).state);
    }

    #[test]
    fn only_the_answer_with_our_state_counts() {
        assert_eq!(callback("GET /?state=abc&code=x%2Fy+z HTTP/1.1", "abc"), Callback::Code("x/y z".into()));
        assert_eq!(callback("GET /?state=other&code=x HTTP/1.1", "abc"), Callback::Refused);
        assert_eq!(callback("GET /?error=access_denied&state=abc HTTP/1.1", "abc"), Callback::Refused);
        assert_eq!(callback("GET /favicon.ico HTTP/1.1", "abc"), Callback::Other);
        assert_eq!(callback("POST /?state=abc&code=x HTTP/1.1", "abc"), Callback::Other);
    }
}
