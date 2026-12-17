use std::sync::Mutex;

use super::http::Reply;
use super::*;

#[derive(Default)]
struct MemoryStore(Mutex<Option<String>>);

impl TokenStore for MemoryStore {
    fn load(&self) -> Option<String> {
        self.0.lock().unwrap().clone()
    }
    fn save(&self, refresh: &str) -> std::io::Result<()> {
        *self.0.lock().unwrap() = Some(refresh.into());
        Ok(())
    }
    fn clear(&self) {
        *self.0.lock().unwrap() = None;
    }
}

/// Antworten der Reihe nach; merkt sich, was gefragt wurde.
#[derive(Default)]
struct FakeHttp {
    forms: Mutex<Vec<(u16, &'static str)>>,
    uploads: Mutex<Vec<(u16, &'static str)>>,
    log: Mutex<Vec<String>>,
}

fn next(queue: &Mutex<Vec<(u16, &'static str)>>) -> Result<Reply, ConnectError> {
    let mut q = queue.lock().unwrap();
    if q.is_empty() {
        return Err(ConnectError::Network);
    }
    let (status, body) = q.remove(0);
    Ok(Reply { status, body: body.into() })
}

impl ConnectHttp for FakeHttp {
    fn form(&self, url: &str, form: &[(&str, &str)]) -> Result<Reply, ConnectError> {
        let refresh = form.iter().find(|(k, _)| *k == "refresh_token" || *k == "token").map_or("", |(_, v)| v);
        self.log.lock().unwrap().push(format!("{} {refresh}", url.rsplit('/').next().unwrap()));
        next(&self.forms)
    }
    fn upload(&self, _: &str, token: &str, _: &[(&str, &str)], _: &[u8]) -> Result<Reply, ConnectError> {
        self.log.lock().unwrap().push(format!("upload {token}"));
        next(&self.uploads)
    }
}

const A1: &str = r#"{"access_token":"a1","refresh_token":"r1","expires_in":120}"#;
const A2: &str = r#"{"access_token":"a2","refresh_token":"r2","expires_in":120}"#;

fn setup(refresh: Option<&str>, forms: Vec<(u16, &'static str)>, uploads: Vec<(u16, &'static str)>) -> (Connect, Arc<FakeHttp>, Arc<MemoryStore>) {
    let http = Arc::new(FakeHttp { forms: Mutex::new(forms), uploads: Mutex::new(uploads), log: Mutex::default() });
    let store = Arc::new(MemoryStore(Mutex::new(refresh.map(String::from))));
    (Connect::new(Config::default(), http.clone(), store.clone()), http, store)
}

#[test]
fn one_access_token_serves_several_parts_and_the_newest_refresh_token_is_kept() {
    let (c, http, store) = setup(Some("r0"), vec![(200, A1)], vec![(200, r#"{"text":"Eins."}"#), (200, r#"{"text":"Zwei."}"#)]);
    assert_eq!(c.transcribe(&[], "de", "id").as_deref(), Ok("Eins."));
    assert_eq!(c.transcribe(&[], "de", "id").as_deref(), Ok("Zwei."));
    assert_eq!(*http.log.lock().unwrap(), ["token r0", "upload a1", "upload a1"]);
    assert_eq!(store.load().as_deref(), Some("r1"));
}

#[test]
fn a_401_is_renewed_exactly_once() {
    let (c, http, _) = setup(Some("r0"), vec![(200, A1), (200, A2)], vec![(401, ""), (200, r#"{"text":"Da."}"#)]);
    assert_eq!(c.transcribe(&[], "de", "id").as_deref(), Ok("Da."));
    assert_eq!(*http.log.lock().unwrap(), ["token r0", "upload a1", "token r1", "upload a2"]);
}

#[test]
fn a_refusal_by_keycloak_ends_the_connection_but_an_outage_does_not() {
    let (c, _, store) = setup(Some("r0"), vec![(503, ""), (400, r#"{"error":"invalid_grant"}"#)], vec![]);
    assert_eq!(c.access_token(), Err(ConnectError::Server(503)));
    assert!(c.connected());
    assert_eq!(c.access_token(), Err(ConnectError::NotConnected));
    assert_eq!(store.load(), None);
    let (c, _, _) = setup(Some("r0"), vec![], vec![]);
    assert_eq!(c.access_token(), Err(ConnectError::Network));
    assert!(c.connected());
}

#[test]
fn every_status_of_the_guide_has_its_own_error() {
    for (status, want) in [(403, ConnectError::Forbidden), (422, ConnectError::TooShort), (429, ConnectError::Busy), (502, ConnectError::Server(502))] {
        let (c, _, _) = setup(Some("r0"), vec![(200, A1)], vec![(status, "")]);
        assert_eq!(c.transcribe(&[], "de", "id"), Err(want));
    }
}

#[test]
fn disconnecting_revokes_and_forgets_even_when_the_server_is_away() {
    let (c, http, _) = setup(Some("r0"), vec![(200, "")], vec![]);
    assert_eq!(c.disconnect(), Ok(()));
    assert_eq!(*http.log.lock().unwrap(), ["revoke r0"]);
    let (c, _, _) = setup(Some("r0"), vec![], vec![]);
    assert_eq!(c.disconnect(), Err(ConnectError::Network));
    assert!(!c.connected());
}
