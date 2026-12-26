//! Auf welchen Ports die Chats dieses Laptops etwas anbieten: Prozesse einer Sitzung, die auf
//! TCP warten. Was andere auf dem Server laufen haben, geht den Laptop nichts an.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;

use deck_core::remote::sync::ask::{Port, worth_forwarding};

use super::tmux::Tmux;
use super::{Dirs, laptop};

const LISTEN: &str = "0A";

/// Socket → Port aus `/proc/net/tcp`.
fn listening(text: &str) -> impl Iterator<Item = (String, u16)> + '_ {
    text.lines().skip(1).filter_map(|l| {
        let f: Vec<&str> = l.split_whitespace().collect();
        let port = u16::from_str_radix(f.get(1)?.rsplit(':').next()?, 16).ok()?;
        (*f.get(3)? == LISTEN).then(|| (format!("socket:[{}]", f.get(9).unwrap_or(&"")), port))
    })
}

fn held(pid: u32, sockets: &BTreeMap<String, u16>) -> Vec<u16> {
    // Claude selbst öffnet Ports für seine eigenen Zwecke.
    if fs::read_to_string(format!("/proc/{pid}/comm")).is_ok_and(|c| c.trim() == "claude") {
        return Vec::new();
    }
    let fds = fs::read_dir(format!("/proc/{pid}/fd")).into_iter().flatten().flatten();
    fds.filter_map(|e| sockets.get(&*fs::read_link(e.path()).ok()?.to_string_lossy()).copied()).collect()
}

pub fn ports(dirs: &Dirs, tmux: &Tmux, deck: &str, sessions: &[String]) -> Vec<Port> {
    let mut sockets = BTreeMap::new();
    for f in ["/proc/net/tcp", "/proc/net/tcp6"] {
        sockets.extend(listening(&fs::read_to_string(f).unwrap_or_default()).filter(|(_, p)| worth_forwarding(*p)));
    }
    let mut out: BTreeSet<Port> = laptop::named_ports(dirs, deck, sessions).into_iter().collect();
    for s in sessions.iter().filter(|_| !sockets.is_empty()) {
        for (pid, _) in tmux.family(s) {
            out.extend(held(pid, &sockets).into_iter().map(|port| Port { port, session: s.clone() }));
        }
    }
    out.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_listening_sockets_count() {
        let t = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n   0: 0100007F:0BB8 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 4711 1\n   1: 0100007F:0BB9 0100007F:1111 01 00000000:00000000 00:00000000 00000000  1000        0 4712 1\n";
        assert_eq!(listening(t).collect::<Vec<_>>(), [("socket:[4711]".to_string(), 3000)]);
    }
}
