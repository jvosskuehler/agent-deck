//! `deck-report <status>`: Claude-Code-Hook, schreibt `state\<slot>.json`.
//! `deck-report progress …`: vom Agenten selbst aufgerufen, schreibt `state\<slot>.progress`.
//! Endet auf jedem Pfad mit Exit 0 (siehe `deck_hooks::run_guarded`).

use std::io::Write;

/// Ausgeben, ohne an einer geschlossenen Pipe zu scheitern (`println!` geriete in Panik).
fn say(line: &str) {
    let _ = writeln!(std::io::stdout(), "{line}");
}

fn main() {
    deck_hooks::run_guarded(|| {
        let args: Vec<String> = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
        let env = deck_hooks::env::HookEnv::from_process();
        if args.first().is_some_and(|a| a == "progress") {
            say(&deck_hooks::progress::run(&args[1..], &env));
            return;
        }
        let status = args.first().map_or("thinking", String::as_str);
        // Wie bisher: ohne Slot wird stdin gar nicht erst gelesen.
        let raw = env.resolve_slot().and_then(|_| deck_hooks::read_stdin());
        let _ = deck_hooks::report::run(status, &env, || raw.clone());
        let data = env.input(raw.as_deref());
        if let Some(out) = deck_hooks::session_rule::output(&env, &data, &deck_hooks::session_rule::own_command(&env)) {
            say(&out);
        }
    })
}
