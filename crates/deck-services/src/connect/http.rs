//! Die Anfragen an Keycloak und ORPHEUS (Schannel, Zertifikate und Proxy von Windows).

use std::time::Duration;

use super::{ConnectError, oauth};
use crate::guard;

pub struct Reply {
    pub status: u16,
    pub body: String,
}

pub trait ConnectHttp: Send + Sync {
    fn form(&self, url: &str, form: &[(&str, &str)]) -> Result<Reply, ConnectError>;
    fn upload(&self, url: &str, token: &str, fields: &[(&str, &str)], wav: &[u8]) -> Result<Reply, ConnectError>;
}

pub struct UreqConnect {
    agent: ureq::Agent,
}

impl UreqConnect {
    pub fn new() -> UreqConnect {
        // PlatformVerifier = Zertifikatsspeicher von Windows; ohne ihn scheitert native-tls.
        let tls = ureq::tls::TlsConfig::builder()
            .provider(ureq::tls::TlsProvider::NativeTls)
            .root_certs(ureq::tls::RootCerts::PlatformVerifier)
            .build();
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(60)))
            .timeout_connect(Some(Duration::from_secs(5)))
            .http_status_as_error(false)
            .tls_config(tls)
            .build()
            .into();
        UreqConnect { agent }
    }

    fn post(&self, url: &str, token: Option<&str>, kind: &str, body: &[u8]) -> Result<Reply, ConnectError> {
        guard::check("ORPHEUS anfragen").map_err(|_| ConnectError::Local)?;
        let mut req = self.agent.post(url).header("Content-Type", kind).header("User-Agent", "agent-deck");
        if let Some(t) = token {
            req = req.header("Authorization", &format!("Bearer {t}"));
        }
        let mut resp = req.send(body).map_err(|_| ConnectError::Network)?;
        let status = resp.status().as_u16();
        Ok(Reply { status, body: resp.body_mut().read_to_string().unwrap_or_default() })
    }
}

impl Default for UreqConnect {
    fn default() -> Self {
        UreqConnect::new()
    }
}

impl ConnectHttp for UreqConnect {
    fn form(&self, url: &str, form: &[(&str, &str)]) -> Result<Reply, ConnectError> {
        self.post(url, None, "application/x-www-form-urlencoded", oauth::encode(form).as_bytes())
    }

    fn upload(&self, url: &str, token: &str, fields: &[(&str, &str)], wav: &[u8]) -> Result<Reply, ConnectError> {
        let boundary = format!("deck-{}", uuid::Uuid::new_v4().simple());
        let kind = format!("multipart/form-data; boundary={boundary}");
        self.post(url, Some(token), &kind, &multipart(&boundary, fields, wav))
    }
}

pub fn multipart(boundary: &str, fields: &[(&str, &str)], wav: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(wav.len() + 1024);
    for (name, value) in fields {
        out.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n").as_bytes());
    }
    out.extend_from_slice(
        format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"diktat.wav\"\r\nContent-Type: audio/wav\r\n\r\n").as_bytes(),
    );
    out.extend_from_slice(wav);
    out.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_form_holds_every_field_and_the_audio_unchanged() {
        let body = multipart("B", &[("language", "de")], &[0, 255, 13, 10]);
        let text = String::from_utf8_lossy(&body);
        assert!(text.starts_with("--B\r\nContent-Disposition: form-data; name=\"language\"\r\n\r\nde\r\n--B\r\n"));
        assert!(text.contains("name=\"file\"; filename=\"diktat.wav\"") && text.ends_with("\r\n--B--\r\n"));
        assert!(body.windows(4).any(|w| w == [0, 255, 13, 10]));
    }
}
