//! Die Anmeldungen auf dem Server, vom Laptop aus: das Fenster führt durch alle fehlenden
//! Konten (`deck-server login`), eine zweite Verbindung nennt jede Anmeldeseite. Die öffnet
//! sich hier im Browser, und ihr Rückweg (`http://localhost:<Port>`) geht durch ssh zurück
//! an `claude` auf dem Server. So reicht je Konto ein Klick, und kein Token verlässt den Server.

use std::io::{BufRead, BufReader};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use deck_core::remote::accounts::{LoginSpec, PAGE_MARK, login_page_port};
use deck_core::remote::host::Host;
use deck_core::remote::launch::encode;

use super::ssh::ssh_exe;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// So lange darf die Weiterleitung bis zum ersten Verbinden brauchen.
const FORWARD_WAIT: Duration = Duration::from_secs(12);

/// Endet mit dem Fenster, auch wenn der Durchgang abbricht.
struct Quiet(Child);

impl Drop for Quiet {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn quiet(args: &[String], stdout: Stdio) -> Option<Quiet> {
    let mut c = Command::new(ssh_exe());
    c.args(args).stdin(Stdio::piped()).stdout(stdout).stderr(Stdio::null()).creation_flags(CREATE_NO_WINDOW);
    c.spawn().ok().map(Quiet)
}

/// `cat` statt `-N`: endet mit stdin, also auch, wenn das Fenster hart geschlossen wird.
fn forward_args(host: &Host, port: u16) -> Vec<String> {
    let mut args = vec!["-o".into(), "ExitOnForwardFailure=yes".into(), "-L".into(), format!("127.0.0.1:{port}:127.0.0.1:{port}")];
    args.extend(host.ssh_args(false, true));
    args.push("cat >/dev/null".into());
    args
}

/// Der Rückweg zu `claude`. `None` = geht hier nicht, etwa weil der Port belegt ist.
fn forward(host: &Host, port: u16) -> Option<Quiet> {
    TcpListener::bind((Ipv4Addr::LOCALHOST, port)).ok()?;
    let mut ssh = quiet(&forward_args(host, port), Stdio::null())?;
    let until = Instant::now() + FORWARD_WAIT;
    while Instant::now() < until && matches!(ssh.0.try_wait(), Ok(None)) {
        if TcpStream::connect_timeout(&(Ipv4Addr::LOCALHOST, port).into(), Duration::from_millis(500)).is_ok() {
            return Some(ssh);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    None
}

fn open_browser(url: &str) {
    let _ = Command::new("rundll32.exe").arg("url.dll,FileProtocolHandler").arg(url).status();
}

/// Öffnet jede Seite, die der Server nennt. Geht der Rückweg nicht, bleibt der Weg, den
/// `claude` im Fenster selbst anbietet: Link öffnen, Code einfügen.
fn follow_pages(host: Host, out: impl BufRead, english: bool) {
    let mut back = None;
    for line in out.lines().map_while(Result::ok) {
        let Some(url) = line.trim_end().strip_prefix(PAGE_MARK) else { continue };
        let Some(port) = login_page_port(url) else { continue };
        drop(back.take());
        back = forward(&host, port);
        if back.is_some() {
            open_browser(url);
        } else {
            println!("\r\n{}\r", if english { "Agent Deck: Please open the link above and paste the code here." } else { "Agent Deck: Bitte den Link oben öffnen und den Code hier einfügen." });
        }
    }
}

/// `true` = danach sind alle Konten angemeldet. `program` ist `deck-server` auf dem Server.
pub fn run(host: &Host, program: &str, spec: &LoginSpec) -> bool {
    let mut args = host.ssh_args(false, true);
    args.push(format!("{program} login-pages {}", spec.run));
    let mut pages = quiet(&args, Stdio::piped());
    if let Some(out) = pages.as_mut().and_then(|p| p.0.stdout.take()) {
        let (host, english) = (host.clone(), spec.english);
        std::thread::spawn(move || follow_pages(host, BufReader::new(out), english));
    }
    let mut args = host.ssh_args(true, false);
    args.push(format!("{program} login {}", encode(spec)));
    Command::new(ssh_exe()).args(&args).status().is_ok_and(|s| s.success())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_way_back_is_only_open_to_this_computer() {
        let args = forward_args(&Host::parse("dev@box:2222").unwrap(), 45454);
        let at = args.iter().position(|a| a == "-L").unwrap();
        assert_eq!(args[at + 1], "127.0.0.1:45454:127.0.0.1:45454");
        assert!(at < args.iter().position(|a| a == "--").unwrap(), "nach -- wäre es ein Kommando");
        assert_eq!(args[args.len() - 2..], ["dev@box", "cat >/dev/null"]);
    }
}
