//! Den sichtbaren Bildschirm einer fremden Konsole lesen. Wie beim Schreiben
//! (`deck_win::console_input`) nur in einem Wegwerfprozess: wer an einer fremden Konsole
//! hängt, wird mit ihr geschlossen. Der Wegwerfprozess ist `agent-deck.exe` selbst mit
//! [`ARG`], damit nichts Eigenes installiert werden muss.

use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE};
use windows::Win32::Storage::FileSystem::{CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING};
use windows::Win32::System::Console::{
    AttachConsole, CONSOLE_SCREEN_BUFFER_INFO, COORD, FreeConsole, GetConsoleScreenBufferInfo, GetStdHandle, ReadConsoleOutputCharacterW,
    STD_OUTPUT_HANDLE, SetStdHandle,
};
use windows::core::w;

use crate::guard;
use crate::types::{Error, Result};

pub const ARG: &str = "--read-console";

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConsoleText {
    pub rows: Vec<String>,
    pub cursor: (usize, usize),
}

/// Über den Wegwerfprozess lesen.
pub fn read_via_helper(pid: u32) -> Result<ConsoleText> {
    guard::check("read_console")?;
    let exe = std::env::current_exe().map_err(|e| Error::Helper(e.to_string()))?;
    let mut child = Command::new(exe)
        .args([ARG, &pid.to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| Error::Helper(format!("Helfer startet nicht: {:?}", e.kind())))?;
    let Some(mut pipe) = child.stdout.take() else { return Err(Error::Helper("kein Rohr".into())) };
    let reader = std::thread::spawn(move || {
        let mut out = String::new();
        let _ = std::io::Read::read_to_string(&mut pipe, &mut out);
        out
    });
    let deadline = Instant::now() + TIMEOUT;
    while matches!(child.try_wait(), Ok(None)) {
        if Instant::now() > deadline {
            let _ = child.kill();
            return Err(Error::Helper("Konsole lesen: Zeitüberschreitung".into()));
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    decode(&reader.join().unwrap_or_default()).ok_or_else(|| Error::Helper("Konsole nicht lesbar".into()))
}

/// Im Wegwerfprozess: gehört dieser Aufruf hierher? Dann lesen, ausgeben und `true`.
pub fn run_as_helper() -> bool {
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() != Some(ARG) {
        return false;
    }
    if let Some(text) = args.next().and_then(|p| p.parse().ok()).and_then(|pid| read_attached(pid).ok()) {
        print!("{}", encode(&text));
    }
    true
}

/// Erste Zeile der Cursor, danach die Zeilen des Bildschirms.
fn encode(t: &ConsoleText) -> String {
    let mut out = format!("{} {}\n", t.cursor.0, t.cursor.1);
    for r in &t.rows {
        out.push_str(&r.replace(['\n', '\r'], " "));
        out.push('\n');
    }
    out
}

fn decode(s: &str) -> Option<ConsoleText> {
    let mut lines = s.split_terminator('\n');
    let (x, y) = lines.next()?.split_once(' ')?;
    Some(ConsoleText { cursor: (x.parse().ok()?, y.parse().ok()?), rows: lines.map(String::from).collect() })
}

fn read_attached(pid: u32) -> Result<ConsoleText> {
    // SAFETY: Konsolen-APIs mit Werten; stdout wird nach dem Lösen wiederhergestellt.
    unsafe {
        let saved = GetStdHandle(STD_OUTPUT_HANDLE).unwrap_or_default();
        let _ = FreeConsole();
        AttachConsole(pid).map_err(|e| Error::win("AttachConsole", e))?;
        let result = read_open();
        let _ = FreeConsole();
        let _ = SetStdHandle(STD_OUTPUT_HANDLE, saved);
        result
    }
}

unsafe fn read_open() -> Result<ConsoleText> {
    // SAFETY: der Prozess hängt an einer Konsole; das Handle wird geschlossen.
    unsafe {
        let access = (GENERIC_READ | GENERIC_WRITE).0;
        let share = FILE_SHARE_READ | FILE_SHARE_WRITE;
        let h = CreateFileW(w!("CONOUT$"), access, share, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None)
            .map_err(|e| Error::win("CreateFileW(CONOUT$)", e))?;
        let text = read_rows(h);
        let _ = CloseHandle(h);
        text
    }
}

unsafe fn read_rows(h: HANDLE) -> Result<ConsoleText> {
    let mut info = CONSOLE_SCREEN_BUFFER_INFO::default();
    // SAFETY: gültiges Handle, Puffer so lang wie eine Zeile.
    unsafe {
        GetConsoleScreenBufferInfo(h, &mut info).map_err(|e| Error::win("GetConsoleScreenBufferInfo", e))?;
        let (top, bottom) = (info.srWindow.Top, info.srWindow.Bottom);
        let mut rows = Vec::new();
        for y in top..=bottom {
            let mut buf = vec![0u16; info.dwSize.X.max(0) as usize];
            let mut n = 0u32;
            ReadConsoleOutputCharacterW(h, &mut buf, COORD { X: 0, Y: y }, &mut n).map_err(|e| Error::win("ReadConsoleOutputCharacterW", e))?;
            rows.push(String::from_utf16_lossy(&buf[..n as usize]));
        }
        let cursor = (info.dwCursorPosition.X.max(0) as usize, (info.dwCursorPosition.Y - top).max(0) as usize);
        Ok(ConsoleText { rows, cursor })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_screen_survives_the_pipe_with_trailing_spaces() {
        let t = ConsoleText { rows: vec!["❯ ä b ".into(), String::new(), "x".into()], cursor: (4, 0) };
        assert_eq!(decode(&encode(&t)), Some(t));
        assert_eq!(decode(""), None);
        assert_eq!(read_via_helper(1), Err(Error::Forbidden("read_console")));
    }
}
