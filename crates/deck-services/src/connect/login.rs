//! Der Listener auf 127.0.0.1, auf den der Browser nach der Anmeldung zurückkommt. Den
//! Port vergibt Windows, nach der Antwort ist er wieder zu.

use std::io::{self, BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

use deck_core::i18n::Lang;

use super::oauth::{Callback, callback};

/// So lange darf die Anmeldung dauern.
pub const WAIT: Duration = Duration::from_secs(5 * 60);

const PAGE: &str = "<!doctype html><html><meta charset=\"utf-8\"><title>Agent Deck</title><body style=\"font-family:system-ui;display:grid;place-items:center;height:90vh;margin:0\"><p style=\"font-size:20px\">{}</p></body></html>";

pub struct Loopback {
    listener: TcpListener,
    port: u16,
}

impl Loopback {
    pub fn bind() -> io::Result<Loopback> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        Ok(Loopback { listener, port })
    }

    pub fn redirect_uri(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    pub fn wait_for_code(self, state: &str, lang: Lang) -> Option<String> {
        self.wait(state, WAIT, lang)
    }

    fn wait(self, state: &str, limit: Duration, lang: Lang) -> Option<String> {
        let deadline = Instant::now() + limit;
        while Instant::now() < deadline {
            let Ok((stream, _)) = self.listener.accept() else {
                std::thread::sleep(Duration::from_millis(50));
                continue;
            };
            match answer(stream, state, lang) {
                Ok(Callback::Code(code)) => return Some(code),
                Ok(Callback::Refused) => return None,
                _ => {}
            }
        }
        None
    }
}

fn answer(mut stream: TcpStream, state: &str, lang: Lang) -> io::Result<Callback> {
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    let mut line = String::new();
    BufReader::new(io::Read::take(&stream, 16 * 1024)).read_line(&mut line)?;
    let result = callback(line.trim_end(), state);
    let (status, text) = match result {
        Callback::Code(_) => ("200 OK", lang.l("Verbunden. Du kannst diesen Tab schließen.", "Connected. You can close this tab.")),
        Callback::Refused => ("200 OK", lang.l("Nicht verbunden. Du kannst es im Agent Deck noch einmal versuchen.", "Not connected. You can try again in Agent Deck.")),
        Callback::Other => ("404 Not Found", ""),
    };
    let body = PAGE.replace("{}", text);
    write!(stream, "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())?;
    stream.flush()?;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use std::io::Read;

    use super::*;

    fn get(uri: &str, path: &str) -> String {
        let mut s = TcpStream::connect(uri.trim_start_matches("http://")).unwrap();
        write!(s, "GET {path} HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
        let mut out = String::new();
        let _ = s.read_to_string(&mut out);
        out
    }

    #[test]
    fn the_browser_comes_back_with_the_code_and_a_favicon_does_not_disturb() {
        let l = Loopback::bind().unwrap();
        let uri = l.redirect_uri();
        let browser = std::thread::spawn(move || (get(&uri, "/favicon.ico"), get(&uri, "/?state=s1&code=c1")));
        assert_eq!(l.wait("s1", Duration::from_secs(10), Lang::German).as_deref(), Some("c1"));
        let (icon, page) = browser.join().unwrap();
        assert!(icon.starts_with("HTTP/1.1 404") && page.contains("Verbunden."));
    }

    #[test]
    fn a_refusal_and_a_silent_browser_both_end_the_login() {
        let l = Loopback::bind().unwrap();
        let uri = l.redirect_uri();
        std::thread::spawn(move || get(&uri, "/?error=access_denied&state=s1"));
        assert_eq!(l.wait("s1", Duration::from_secs(10), Lang::German), None);
        assert_eq!(Loopback::bind().unwrap().wait("s1", Duration::from_millis(120), Lang::German), None);
    }
}
