//! `deck-chat worker …`: Aufträge an die andere Seite geben und auf ihr Ergebnis warten. Die
//! Regeln dort stehen in [`super::task`].

use std::path::Path;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use super::command::Desk;
use super::post::fresh_id;
use super::task::{Do, Report, Task, DEFAULT_MODEL};
use crate::orphans::marker::MARKER_VAR;

/// Bis dahin hat die andere Seite den Auftrag ausgeführt oder abgelehnt.
const PATIENCE: Duration = Duration::from_secs(40);
/// So lange darf er hier liegen, die Verbindung holt ihn jede Sekunde ab.
const PICKUP: Duration = Duration::from_secs(5);
/// So oft fragt `wait` nach.
const ASK_EVERY: Duration = Duration::from_secs(5);
/// Exit-Code von `deck-worker wait`, solange der Arbeiter läuft.
const RUNNING: i32 = 124;

pub fn usage(desk: &Desk) -> String {
    let (c, there) = (&desk.command, desk.place.other().name());
    format!(
        "{c} worker start <name> --cwd <folder> (--prompt \"<text>\" | --prompt-file <path>) [--model <m>] [--effort <e>]\n\
         \x20                               a new worker on the {there}; <folder> is below its repos folder, e.g. wt/4500-api;\n\
         \x20                               without --model it runs on {DEFAULT_MODEL}\n\
         {c} worker wait <name> [--timeout <seconds>]   its result, as soon as it is done (run it in the background)\n\
         {c} worker list                 the workers started from here on the {there}\n\
         {c} worker send <name> \"<text>\"  another message to a running one\n\
         {c} worker stop <name>"
    )
}

enum Order {
    Once(String, Do),
    Wait(String, Duration),
}

fn parse(args: &[String]) -> Result<Order, String> {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let once = |name: &str, what| Ok(Order::Once(name.into(), what));
    match words.as_slice() {
        ["list"] => once("", Do::List),
        ["stop", name] => once(name, Do::Stop),
        ["send", name, text] => once(name, Do::Send { text: text.to_string() }),
        ["wait", name] => Ok(Order::Wait(name.to_string(), Duration::from_secs(24 * 3600))),
        ["wait", name, "--timeout", s] => Ok(Order::Wait(name.to_string(), Duration::from_secs(s.parse().map_err(|_| "--timeout takes seconds")?))),
        ["start", name, rest @ ..] if rest.len() % 2 == 0 => {
            let (mut cwd, mut prompt, mut model, mut effort) = (None, None, None, None);
            for pair in rest.chunks(2) {
                let value = pair[1].to_string();
                match pair[0] {
                    "--cwd" => cwd = Some(value),
                    "--prompt" => prompt = Some(value),
                    "--prompt-file" => prompt = Some(std::fs::read_to_string(Path::new(&value)).map_err(|e| format!("CHAT_TEXT_UNREADABLE: {value} ({:?})", e.kind()))?),
                    "--model" => model = Some(value),
                    "--effort" => effort = Some(value),
                    other => return Err(format!("{other} does not exist here: permissions and account are up to the other machine.")),
                }
            }
            once(name, Do::Start { cwd: cwd.ok_or("--cwd is missing")?, prompt: prompt.filter(|p| !p.trim().is_empty()).ok_or("the prompt is missing")?, model, effort })
        }
        _ => Err(String::new()),
    }
}

pub fn run(desk: &Desk, args: &[String]) -> (i32, String) {
    match parse(args) {
        Ok(Order::Once(name, what)) => ask(desk, &name, what).map_or_else(|e| (1, e), |r| (r.code, r.text)),
        Ok(Order::Wait(name, time)) => wait(desk, &name, time),
        Err(e) => (2, format!("{e}\n{}", usage(desk)).trim_start().to_string()),
    }
}

/// Ein Aussetzer der Verbindung beendet das Warten nicht: der Arbeiter läuft ja weiter.
fn wait(desk: &Desk, name: &str, time: Duration) -> (i32, String) {
    let until = Instant::now() + time;
    loop {
        let last = match ask(desk, name, Do::Result) {
            Ok(r) if r.code != RUNNING => return (r.code, r.text),
            Ok(r) => r.text,
            Err(e) if desk.asks_first => return (1, e),
            Err(e) => e,
        };
        if Instant::now() + ASK_EVERY > until {
            return (RUNNING, format!("Not done yet. {last}"));
        }
        std::thread::sleep(ASK_EVERY);
    }
}

fn ask(desk: &Desk, name: &str, what: Do) -> Result<Report, String> {
    let there = desk.place.other().name();
    if desk.asks_first {
        return Err("CHAT_NEEDS_APPROVAL: the user's setting isolatePeerMachines asks for approval of everything that goes to another machine.".into());
    }
    let cut = || Err(format!("WORKER_NOT_CONNECTED: the {there} is not connected right now, nothing was sent. Try again later or tell the user."));
    if !desk.post.is_up() {
        return cut();
    }
    let own = desk.own();
    let task = Task {
        id: fresh_id(desk.place),
        name: name.into(),
        what,
        from: own.map(|r| r.chat.clone()),
        shell: std::env::var(MARKER_VAR).ok().filter(|v| !v.is_empty()),
        bypass: own.and_then(|r| r.bypass),
        at: SystemTime::now().duration_since(UNIX_EPOCH).map_or(desk.now, |d| d.as_secs_f64()),
    };
    desk.post.ask(&task).map_err(|e| format!("CHAT_LETTER_UNSAVED ({:?})", e.kind()))?;
    let (sent, mut picked_up) = (Instant::now(), false);
    loop {
        if let Some(r) = desk.post.answered(&task.id) {
            return Ok(r);
        }
        // Ein hart beendetes Deck hinterlässt sein Lebenszeichen noch eine Weile.
        if !picked_up && sent.elapsed() >= PICKUP {
            if desk.post.withdraw(&task.id) {
                return cut();
            }
            picked_up = true;
        }
        if sent.elapsed() >= PATIENCE {
            return Err(format!("WORKER_NO_ANSWER: the {there} did not answer. The order may still have arrived: check with `{} worker list` before you repeat it.", desk.command));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}
