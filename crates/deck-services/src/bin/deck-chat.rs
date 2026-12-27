//! `deck-chat`: aus einem Chat heraus anderen Chats schreiben, auf dem Laptop und auf dem
//! Server (`deck_core::chats`). Bedienung in `docs/BETRIEB.md`.

use std::io::Read;
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use deck_core::chats::command::{Desk, asks_first, own_session};
use deck_core::chats::post::Post;
use deck_core::chats::{DIR, Place};
use deck_core::paths::{app_dir, claude_dir, state_dir};
use deck_services::chats::{Lines, command};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let bin = std::env::current_exe().ok().and_then(|p| p.parent().map(command));
    let claude = claude_dir();
    let desk = Desk {
        post: Post::new(app_dir().join(DIR)),
        place: Place::Laptop,
        here: Lines::default().here(&claude, &state_dir()),
        me: own_session(),
        asks_first: asks_first(&claude),
        command: bin.unwrap_or_else(|| "deck-chat".into()),
        now: SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64()),
    };
    let (code, text) = desk.run(&args, &mut || {
        // PowerShell reicht Text je nach Fassung nicht als UTF-8 weiter.
        let mut raw = Vec::new();
        std::io::stdin().read_to_end(&mut raw).map(|_| String::from_utf8_lossy(&raw).into_owned())
    });
    println!("{text}");
    ExitCode::from(u8::try_from(code).unwrap_or(1))
}
