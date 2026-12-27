//! Zwischen ssh und `tmux`: reicht alles durch und setzt dabei zerteilte Tasten zusammen
//! ([`deck_core::remote::keys`]). `tmux` hängt dafür an einem eigenen Terminal.

use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, RawFd};
use std::os::unix::process::CommandExt;
use std::process::{Command, ExitStatus};
use std::sync::atomic::{AtomicI32, Ordering};
use std::time::Instant;

use deck_core::remote::keys::Keys;

/// Das Terminal von `tmux`, für den Signalhandler.
static INNER: AtomicI32 = AtomicI32::new(-1);

/// `cmd` in einem eigenen Terminal, verbunden mit dem dieses Prozesses. Geht das nicht (keins
/// da), läuft es unmittelbar.
pub fn run(mut cmd: Command) -> io::Result<ExitStatus> {
    let Some((master, slave)) = open_like_ours() else { return cmd.status() };
    cmd.stdin(slave.try_clone()?).stdout(slave.try_clone()?).stderr(slave);
    // SAFETY: zwischen fork und exec nur async-signal-sichere Aufrufe.
    unsafe {
        cmd.pre_exec(|| {
            if libc::setsid() < 0 || libc::ioctl(0, libc::TIOCSCTTY as _, 0) < 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let mut child = cmd.spawn()?;
    // Sonst hielte `cmd` das Terminal hier offen, und sein Ende bliebe unbemerkt.
    drop(cmd);
    follow_size(master.as_raw_fd());
    let raw = Raw::set();
    let mut keyboard = master.try_clone()?;
    std::thread::spawn(move || pass_keys(&mut keyboard));
    pass_screen(master);
    let status = child.wait();
    INNER.store(-1, Ordering::Relaxed);
    drop(raw);
    status
}

fn open_like_ours() -> Option<(File, File)> {
    let (mut master, mut slave) = (-1, -1);
    // SAFETY: beide Strukturen werden vor Gebrauch von tcgetattr/ioctl gefüllt; die neuen
    // Deskriptoren gehören danach nur den beiden `File`.
    unsafe {
        let mut mode: libc::termios = std::mem::zeroed();
        let mut size: libc::winsize = std::mem::zeroed();
        if libc::tcgetattr(0, &raw mut mode) != 0 || libc::ioctl(0, libc::TIOCGWINSZ as _, &raw mut size) != 0 {
            return None;
        }
        if libc::openpty(&raw mut master, &raw mut slave, std::ptr::null_mut(), &raw const mode as _, &raw const size as _) != 0 {
            return None;
        }
        // Erbte `tmux` das eigene Ende, bekäme es nie mit, dass das Fenster zu ist.
        libc::fcntl(master, libc::F_SETFD, libc::FD_CLOEXEC);
        libc::fcntl(slave, libc::F_SETFD, libc::FD_CLOEXEC);
        Some((File::from_raw_fd(master), File::from_raw_fd(slave)))
    }
}

extern "C" fn copy_size(_: libc::c_int) {
    let inner = INNER.load(Ordering::Relaxed);
    // SAFETY: ioctl ist hier async-signal-sicher; ein ungültiger Deskriptor meldet nur EBADF.
    unsafe {
        let mut size: libc::winsize = std::mem::zeroed();
        if inner >= 0 && libc::ioctl(0, libc::TIOCGWINSZ as _, &raw mut size) == 0 {
            libc::ioctl(inner, libc::TIOCSWINSZ as _, &raw const size);
        }
    }
}

fn follow_size(master: RawFd) {
    INNER.store(master, Ordering::Relaxed);
    // SAFETY: der Handler ist eine `extern "C"`-Funktion ohne Zugriff auf Rust-Zustand.
    unsafe {
        let mut act: libc::sigaction = std::mem::zeroed();
        act.sa_sigaction = copy_size as extern "C" fn(libc::c_int) as usize;
        act.sa_flags = libc::SA_RESTART;
        libc::sigaction(libc::SIGWINCH, &raw const act, std::ptr::null_mut());
    }
    // Eine Änderung zwischen Anlegen und Handler meldet niemand mehr.
    copy_size(0);
}

/// Das eigene Terminal roh, bis zum Ende.
struct Raw(libc::termios);

impl Raw {
    fn set() -> Option<Raw> {
        // SAFETY: tcgetattr füllt die Struktur, sonst wird sie nicht benutzt.
        unsafe {
            let mut old: libc::termios = std::mem::zeroed();
            if libc::tcgetattr(0, &raw mut old) != 0 {
                return None;
            }
            let mut raw = old;
            libc::cfmakeraw(&raw mut raw);
            libc::tcsetattr(0, libc::TCSANOW, &raw const raw);
            Some(Raw(old))
        }
    }
}

impl Drop for Raw {
    fn drop(&mut self) {
        // SAFETY: die Struktur stammt aus tcgetattr.
        unsafe { libc::tcsetattr(0, libc::TCSANOW, &raw const self.0) };
    }
}

fn pass_screen(mut from: File) {
    let (mut buf, mut out) = ([0; 65536], io::stdout());
    loop {
        match from.read(&mut buf) {
            Ok(n) if n > 0 => {
                if out.write_all(&buf[..n]).and_then(|()| out.flush()).is_err() {
                    return;
                }
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            _ => return,
        }
    }
}

fn pass_keys(to: &mut File) {
    let (mut keys, mut buf) = (Keys::default(), [0; 4096]);
    // Ab dem letzten Stück gezählt: solange etwas kommt, lebt die Leitung.
    let mut since = Instant::now();
    loop {
        let wait = keys.patience().map_or(-1, |p| i32::try_from(p.saturating_sub(since.elapsed()).as_millis()).unwrap_or(i32::MAX));
        let mut fd = libc::pollfd { fd: 0, events: libc::POLLIN, revents: 0 };
        // SAFETY: genau ein gültiger Eintrag.
        let ready = unsafe { libc::poll(&raw mut fd, 1, wait) };
        let out = match ready {
            0 => keys.give_up(),
            n if n < 0 => continue,
            _ => {
                // SAFETY: liest höchstens `buf.len()` Bytes in `buf`; an `stdin()` hinge ein Puffer,
                // von dem `poll` nichts weiß.
                let n = unsafe { libc::read(0, buf.as_mut_ptr().cast(), buf.len()) };
                match usize::try_from(n) {
                    Ok(n) if n > 0 => {
                        since = Instant::now();
                        keys.push(&buf[..n])
                    }
                    Err(_) if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted => continue,
                    _ => {
                        hang_up();
                        return;
                    }
                }
            }
        };
        if to.write_all(&out).is_err() {
            return;
        }
    }
}

/// Das Fenster ist weg: wie sonst durch SIGHUP von ssh. Die Sitzung läuft ohne Betrachter weiter.
fn hang_up() {
    // SAFETY: Signal an den eigenen Prozess.
    unsafe { libc::raise(libc::SIGHUP) };
}
