//! Webseiten, die ein Chat auf dem Server startet, unter demselben Port auf dem Laptop. Nur
//! für diesen Rechner (127.0.0.1); ist der Port hier schon vergeben, bleibt er, wie er ist.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use deck_core::remote::host::Host;
use deck_core::remote::sync::ask::Port;

use super::super::ssh::{Link, Ssh};

/// Eine offene Weiterleitung. Endet ihr ssh von selbst, steht `over`.
struct Tunnel {
    _input: Box<dyn Write + Send>,
    abort: Box<dyn Fn() + Send + Sync>,
    over: Arc<AtomicBool>,
}

impl Tunnel {
    fn new(l: Link) -> Tunnel {
        let over = Arc::new(AtomicBool::new(false));
        let (ended, mut output) = (over.clone(), l.output);
        std::thread::spawn(move || {
            let _ = output.read_to_end(&mut Vec::new());
            ended.store(true, Ordering::Relaxed);
            (l.finish)();
        });
        Tunnel { _input: l.input, abort: l.abort, over }
    }

    fn is_over(&self) -> bool {
        self.over.load(Ordering::Relaxed)
    }
}

#[derive(Default)]
pub struct Tunnels {
    open: BTreeMap<u16, Tunnel>,
    busy: Vec<u16>,
    wanted: Vec<Port>,
}

/// Hört hier schon etwas auf dem Port?
fn taken(port: u16) -> bool {
    [IpAddr::V4(Ipv4Addr::LOCALHOST), IpAddr::V6(Ipv6Addr::LOCALHOST)].into_iter().any(|ip| TcpStream::connect_timeout(&SocketAddr::new(ip, port), Duration::from_millis(300)).is_ok())
}

impl Tunnels {
    /// Den Stand auf `wanted` bringen; liefert, was dabei nicht ging.
    pub fn set(&mut self, ssh: &dyn Ssh, host: &Host, wanted: &[Port]) -> Vec<String> {
        self.wanted = wanted.to_vec();
        let ports: BTreeSet<u16> = wanted.iter().map(|p| p.port).collect();
        self.open.retain(|p, l| {
            let keep = ports.contains(p) && !l.is_over();
            if !keep {
                (l.abort)();
            }
            keep
        });
        self.busy.clear();
        let mut failed = Vec::new();
        for p in ports {
            if self.open.contains_key(&p) {
                continue;
            }
            if taken(p) {
                self.busy.push(p);
                continue;
            }
            match ssh.forward(host, p) {
                Ok(l) => drop(self.open.insert(p, Tunnel::new(l))),
                Err(e) => failed.push(format!("REMOTE_PORT_FAILED: {p}: {e}")),
            }
        }
        failed
    }

    /// Noch einmal versuchen, was abriss oder belegt war; `false` = es gab nichts zu tun.
    pub fn repair(&mut self, ssh: &dyn Ssh, host: &Host) -> bool {
        let needed = !self.busy.is_empty() || self.open.values().any(Tunnel::is_over);
        if needed {
            self.set(ssh, host, &self.wanted.clone());
        }
        needed
    }

    pub fn clear(&mut self) {
        self.wanted.clear();
        self.busy.clear();
        for l in std::mem::take(&mut self.open).into_values() {
            (l.abort)();
        }
    }

    pub fn ports(&self) -> Vec<u16> {
        self.open.keys().copied().collect()
    }

    /// Hier schon vergeben.
    pub fn busy(&self) -> Vec<u16> {
        self.busy.clone()
    }
}

impl Drop for Tunnels {
    fn drop(&mut self) {
        self.clear();
    }
}
