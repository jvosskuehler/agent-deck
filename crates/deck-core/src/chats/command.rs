//! `deck-chat list | send`: der Teil, der auf Laptop und Server gleich ist. Die Ausgaben sind
//! englisch, sie liest Claude.

use std::path::Path;
use std::time::{Duration, Instant};

use super::letter::{Letter, MAX_TEXT, deliver};
use super::post::{Outcome, Post, fresh_id};
use super::roster::Running;
use super::{Chat, Place, find, order};
use crate::paths::load_json;

/// So lange wartet der Absender auf die Bestätigung der anderen Seite.
const PATIENCE: Duration = Duration::from_secs(12);

pub struct Desk {
    pub post: Post,
    pub place: Place,
    pub here: Vec<Running>,
    /// Session-Id des Chats, der den Befehl gibt.
    pub me: Option<String>,
    /// Nachrichten über Rechnergrenzen will der Nutzer einzeln freigeben ([`asks_first`]).
    pub asks_first: bool,
    /// Wie der Chat hier `deck-chat` aufruft.
    pub command: String,
    pub now: f64,
}

/// Claude Codes `isolatePeerMachines`: über Rechnergrenzen nur mit Freigabe. Die kann hier
/// niemand geben, also gar nicht.
pub fn asks_first(claude_dir: &Path) -> bool {
    load_json(&claude_dir.join("settings.json")).and_then(|v| v.get("isolatePeerMachines")?.as_bool()) == Some(true)
}

fn row(c: &Chat, place: Place, me: bool) -> String {
    let state = if c.busy { "busy" } else { "idle" };
    let title = if c.title.is_empty() { "(no title yet)" } else { &c.title };
    format!("{}\t{}\t{state}\t{title}{}", c.address(), place.name(), if me { "  (this chat)" } else { "" })
}

impl Desk {
    pub fn run(&self, args: &[String], stdin: &mut dyn FnMut() -> std::io::Result<String>) -> (i32, String) {
        let word = |i: usize| args.get(i).map_or("", String::as_str);
        if word(0) == "worker" {
            return order::run(self, &args[1..]);
        }
        let text = match (word(0), args.len()) {
            ("list", 1) => return (0, self.list()),
            ("send", 3) if word(2) == "-" => stdin().map_err(|e| format!("CHAT_TEXT_UNREADABLE ({:?})", e.kind())),
            ("send", 4) if word(2) == "--file" => std::fs::read_to_string(word(3)).map_err(|e| format!("CHAT_TEXT_UNREADABLE: {} ({:?})", word(3), e.kind())),
            ("send", 3) => Ok(word(2).to_string()),
            _ => return (2, self.usage()),
        };
        match text.and_then(|t| self.send(word(1), t.trim())) {
            Ok(t) => (0, t),
            Err(t) => (1, t),
        }
    }

    fn usage(&self) -> String {
        let c = &self.command;
        format!(
            "{c} list                        every running chat, on the laptop and on the server\n\
             {c} send <chat> \"<text>\"        write to one of them; <chat> = its address or title\n\
             {c} send <chat> --file <path>   the same with the text from a file\n\
             {c} send <chat> -               the same with the text from stdin\n\
             {}", order::usage(self)
        )
    }

    pub(super) fn own(&self) -> Option<&Running> {
        self.here.iter().find(|r| self.is_me(&r.chat))
    }

    fn is_me(&self, c: &Chat) -> bool {
        self.me.as_deref() == Some(c.id.as_str())
    }

    fn list(&self) -> String {
        let other = self.place.other();
        let mut out: Vec<String> = self.here.iter().map(|r| row(&r.chat, self.place, self.is_me(&r.chat))).collect();
        out.extend(self.post.there().iter().map(|c| row(c, other, false)));
        if !self.post.is_up() {
            out.push(format!("Note: the {} is not connected. Its chats are listed as they were last seen; a message waits up to a day for it.", other.name()));
        }
        out.join("\n")
    }

    fn send(&self, word: &str, text: &str) -> Result<String, String> {
        if text.is_empty() || text.len() > MAX_TEXT {
            return Err(format!("CHAT_TEXT_INVALID: the text is empty or longer than {MAX_TEXT} bytes."));
        }
        let there = self.post.there();
        let all: Vec<&Chat> = self.here.iter().map(|r| &r.chat).chain(&there).collect();
        let to = find(&all, word)?;
        if self.is_me(to) {
            return Err("CHAT_IS_SELF: that is this chat.".into());
        }
        let own = self.own();
        let letter = Letter {
            id: fresh_id(self.place),
            to: to.clone(),
            from: own.map(|r| r.chat.clone()),
            place: self.place,
            bypass: own.and_then(|r| r.bypass),
            text: text.into(),
            at: self.now,
        };
        let name = format!("{} ({})", to.address(), to.title);
        let sent = |place: Place| format!("Delivered to {name} on the {}. An answer arrives here by itself as a message; do not wait or poll for it.", place.name());
        if let Some(r) = self.here.iter().find(|r| r.chat == *to) {
            return deliver(r, &letter.line(&self.command)).map(|()| sent(self.place));
        }
        if self.asks_first {
            return Err("CHAT_NEEDS_APPROVAL: the user's setting isolatePeerMachines asks for approval of every message to another machine. Ask the user to pass it on.".into());
        }
        self.post.put(&letter).map_err(|e| format!("CHAT_LETTER_UNSAVED ({:?})", e.kind()))?;
        self.wait(&letter.id, self.post.is_up(), sent(self.place.other()))
    }

    fn wait(&self, id: &str, up: bool, sent: String) -> Result<String, String> {
        let told = |o: Outcome| if o.problem.is_empty() { Ok(sent.clone()) } else { Err(o.problem) };
        let until = Instant::now() + if up { PATIENCE } else { Duration::ZERO };
        loop {
            if let Some(o) = self.post.outcome(id) {
                return told(o);
            }
            if Instant::now() >= until {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        self.post.leave(id).map_err(|e| format!("CHAT_LETTER_UNSAVED ({:?})", e.kind()))?;
        // Kam es genau in diesem Moment noch an?
        self.post.outcome(id).map_or_else(
            || Ok(format!("The {} is not connected. The message goes out as soon as it is back, at most a day later. If that fails, you get a message.", self.place.other().name())),
            told,
        )
    }
}

/// Der Hinweis, den ein Chat beim Start bekommt.
pub fn rule(command: &str, place: Place) -> String {
    format!(
        "Agent Deck chats: this chat runs on the {here}, and you can always reach the user's {there} as well. When a task needs the {there} ({good}), have it done there yourself instead of handing it to the user: `{command} worker start <name> --cwd <folder below the repos folder there> --prompt \"<task>\"` starts a worker, `{command} worker wait <name>` in the background brings its result, `{command} worker` shows the rest. To write to another running chat on either machine, under any of the user's Claude accounts, use `{command} send <chat> \"<text>\"`; `{command} list` shows them with address, place and title. SendMessage and ListAgents only reach this machine or the same account. Write to another chat when the user asks for it or when work clearly depends on it, never just to report progress.",
        here = place.name(),
        there = place.other().name(),
        good = match place {
            Place::Server => "Windows programs, the user's signed-in browser, files that only exist there",
            Place::Laptop => "Linux, Docker, long builds and tests, work that goes on while the laptop is off",
        }
    )
}

/// Für `me`: die Session, in deren Shell der Befehl läuft.
pub fn own_session() -> Option<String> {
    std::env::var("CLAUDE_CODE_SESSION_ID").ok().filter(|s| !s.is_empty())
}
