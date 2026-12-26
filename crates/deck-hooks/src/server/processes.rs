//! Die Prozesse einer Sitzung über `/proc`.

use std::fs;
use std::os::unix::fs::MetadataExt;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Nummer und Startzeit: eine Nummer allein vergibt Linux irgendwann neu.
pub type Process = (u32, u64);

struct Entry {
    pid: u32,
    parent: u32,
    started: u64,
}

fn read(pid: u32) -> Option<Entry> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // Der Programmname steht in Klammern und darf selbst welche enthalten.
    let fields: Vec<&str> = stat.get(stat.rfind(')')? + 2..)?.split(' ').collect();
    let gone = matches!(*fields.first()?, "Z" | "X");
    (!gone).then_some(Entry { pid, parent: fields.get(1)?.parse().ok()?, started: fields.get(19)?.parse().ok()? })
}

/// Startzeit in Takten seit dem Hochfahren; `None` = es gibt ihn nicht (mehr).
pub fn started(pid: u32) -> Option<u64> {
    read(pid).map(|e| e.started)
}

/// `roots` und alles, was sie gestartet haben. Ohne Prozesse anderer Nutzer (`sudo`): die
/// ließen sich nicht beenden, und `claude` ist nie einer davon.
pub fn family(roots: &[u32]) -> Vec<Process> {
    let all: Vec<Entry> = fs::read_dir("/proc").into_iter().flatten().flatten().filter_map(|e| read(e.file_name().to_str()?.parse().ok()?)).collect();
    let mut out: Vec<Process> = all.iter().filter(|p| roots.contains(&p.pid)).map(|p| (p.pid, p.started)).collect();
    let mut i = 0;
    while i < out.len() {
        let parent = out[i].0;
        out.extend(all.iter().filter(|p| p.parent == parent && p.pid != parent).map(|p| (p.pid, p.started)));
        i += 1;
    }
    let user = |p: &str| fs::metadata(format!("/proc/{p}")).ok().map(|m| m.uid());
    let own = user("self");
    out.retain(|(pid, _)| user(&pid.to_string()) == own);
    out
}

/// Wartet bis zu `grace`, dass alle enden, und beendet dann den Rest hart.
pub fn end(all: &[Process], grace: Duration) -> bool {
    let alive = || all.iter().filter(|(pid, started)| read(*pid).is_some_and(|now| now.started == *started)).map(|(pid, _)| pid.to_string()).collect::<Vec<_>>();
    let wait = |limit: Duration| {
        let begin = Instant::now();
        while !alive().is_empty() && begin.elapsed() < limit {
            std::thread::sleep(Duration::from_millis(50));
        }
        alive()
    };
    let left = wait(grace);
    if left.is_empty() {
        return true;
    }
    let _ = Command::new("kill").arg("-KILL").args(&left).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
    wait(Duration::from_secs(2)).is_empty()
}
