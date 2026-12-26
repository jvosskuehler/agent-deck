//! Ein gestartetes `claude -p` mit Zeilen über stdin und stdout, dazu die Uhr.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use deck_core::claude::exit_reason::exit_reason;
use deck_core::worker::args::CLEARED_ENV;
use deck_core::worker::record::Proc;

use crate::sys::{ClaudeProc, Clock, Line};

fn other(e: &str) -> io::Error {
    io::Error::other(e.to_string())
}

/// Der Aufruf von claude ohne das, was ein Arbeiter nicht erben darf.
pub fn command(exe: &Path, args: &[String], cwd: &Path, config_dir: &Path) -> Command {
    let mut cmd = Command::new(exe);
    cmd.args(args).current_dir(cwd).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    for key in CLEARED_ENV {
        cmd.env_remove(key);
    }
    cmd.env("CLAUDE_CONFIG_DIR", config_dir);
    cmd
}

/// `started`: Startzeit eines Prozesses, wie [`Proc`] sie auf diesem System führt.
pub fn spawn(mut cmd: Command, started: fn(u32) -> Option<u64>) -> io::Result<Box<dyn ClaudeProc>> {
    let mut child = cmd.spawn()?;
    let pid = child.id();
    let proc = Proc { pid, started: started(pid).unwrap_or(0) };
    let lines = read_lines(child.stdout.take().ok_or_else(|| other("kein stdout"))?);
    let errors = Arc::new(Mutex::new(Vec::new()));
    let reader = child.stderr.take().map(|err| read_tail(err, errors.clone()));
    let stdin = child.stdin.take();
    Ok(Box::new(RealProc { child, stdin, lines, proc, errors, reader }))
}

/// So viel vom Ende der Fehlerausgabe reicht für den Grund.
const TAIL_BYTES: usize = 4096;

/// Immer leeren, damit claude nicht an einem vollen Puffer hängt; behalten wird nur das Ende.
fn read_tail(mut err: impl Read + Send + 'static, tail: Arc<Mutex<Vec<u8>>>) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let mut buf = [0; TAIL_BYTES];
        loop {
            let n = match err.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            };
            let mut t = tail.lock().unwrap_or_else(|e| e.into_inner());
            t.extend_from_slice(&buf[..n]);
            let over = t.len().saturating_sub(TAIL_BYTES);
            t.drain(..over);
        }
    })
}

fn read_lines(out: impl Read + Send + 'static) -> Receiver<String> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(out).lines() {
            let Ok(line) = line else { break };
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    rx
}

struct RealProc {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<String>,
    proc: Proc,
    errors: Arc<Mutex<Vec<u8>>>,
    reader: Option<std::thread::JoinHandle<()>>,
}

impl ClaudeProc for RealProc {
    fn proc(&self) -> Proc {
        self.proc
    }

    fn send(&mut self, line: &str) -> io::Result<()> {
        let stdin = self.stdin.as_mut().ok_or_else(|| other("stdin ist zu"))?;
        stdin.write_all(line.as_bytes())?;
        stdin.write_all(b"\n")?;
        stdin.flush()
    }

    fn close_stdin(&mut self) {
        self.stdin = None;
    }

    fn next_line(&mut self, wait: Duration) -> Line {
        match self.lines.recv_timeout(wait) {
            Ok(l) => Line::Text(l),
            Err(RecvTimeoutError::Timeout) => Line::Idle,
            Err(RecvTimeoutError::Disconnected) => Line::Closed,
        }
    }

    fn wait_exit(&mut self) -> Option<i32> {
        self.stdin = None;
        let code = self.child.wait().ok().and_then(|s| s.code());
        // Ein Enkel kann die Fehlerausgabe offen halten: kurz warten, nie hängen.
        for _ in 0..20 {
            if self.reader.as_ref().is_none_or(|r| r.is_finished()) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        code
    }

    fn exit_reason(&self) -> Option<&'static str> {
        exit_reason(&String::from_utf8_lossy(&self.errors.lock().unwrap_or_else(|e| e.into_inner())))
    }
}

pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> f64 {
        SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
    }

    fn sleep(&self, secs: f64) {
        std::thread::sleep(Duration::from_secs_f64(secs.max(0.0)));
    }
}
