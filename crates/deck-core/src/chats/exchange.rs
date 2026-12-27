//! Ein Ende der Brücke. Laptop und Server tun dasselbe: sagen, welche Chats hier laufen,
//! Nachrichten hinausgeben, bis sie bestätigt sind, und ankommende zustellen.

use std::collections::BTreeSet;
use std::io;

use serde::{Deserialize, Serialize};

use super::letter::{Letter, deliver};
use super::post::{Outcome, Post, valid_id};
use super::roster::Running;
use super::task::{Report, Task};
use super::{COMMAND, Chat, Place};

/// So lange wartet eine Nachricht auf die andere Seite.
const KEPT_S: f64 = 24.0 * 3600.0;

/// Was die Brücke über die Verbindung schickt, in beide Richtungen.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "m", rename_all = "snake_case")]
pub enum Mail {
    Chats { all: Vec<Chat> },
    Letter { letter: Box<Letter> },
    Done { outcome: Outcome },
    Task { task: Box<Task> },
    Report { report: Report },
}

pub struct Exchange {
    post: Post,
    place: Place,
    /// Wie ein Chat hier `deck-chat` aufruft.
    command: String,
    sent: BTreeSet<String>,
    told: Option<Vec<Chat>>,
}

impl Exchange {
    /// Je Verbindung ein neues: was die vorige nicht bestätigt bekam, geht noch einmal hinaus.
    pub fn new(post: Post, place: Place, command: Option<String>) -> Exchange {
        Exchange { post, place, command: command.unwrap_or_else(|| COMMAND.into()), sent: BTreeSet::new(), told: None }
    }

    /// Regelmäßig: was die andere Seite noch nicht weiß.
    pub fn tick(&mut self, here: &[Running], now: f64) -> io::Result<Vec<Mail>> {
        self.post.touch()?;
        let mut out = Vec::new();
        let all: Vec<Chat> = here.iter().map(|r| r.chat.clone()).collect();
        if self.told.as_ref() != Some(&all) {
            out.push(Mail::Chats { all: all.clone() });
            self.told = Some(all);
        }
        for letter in self.post.waiting() {
            if now - letter.at > KEPT_S {
                let problem = format!("CHAT_LETTER_EXPIRED: the {} was not connected for a day.", self.place.other().name());
                self.settle(Outcome { id: letter.id, problem }, here)?;
            } else if self.sent.insert(letter.id.clone()) {
                out.push(Mail::Letter { letter: Box::new(letter) });
            }
        }
        out.extend(self.post.tasks(now).into_iter().map(|t| Mail::Task { task: Box::new(t) }));
        Ok(out)
    }

    pub fn take(&mut self, mail: Mail, here: &[Running]) -> io::Result<Vec<Mail>> {
        match mail {
            Mail::Chats { all } => self.post.set_there(&all).map(|()| Vec::new()),
            Mail::Done { outcome } => self.settle(outcome, here).map(|()| Vec::new()),
            Mail::Letter { letter } if valid_id(&letter.id) => {
                let outcome = match self.post.delivered(&letter.id) {
                    Some(o) => o,
                    None => {
                        let o = Outcome { id: letter.id.clone(), problem: self.hand_over(&letter, here).err().unwrap_or_default() };
                        self.post.remember(&o)?;
                        o
                    }
                };
                Ok(vec![Mail::Done { outcome }])
            }
            Mail::Report { report } => self.post.answer(&report).map(|()| Vec::new()),
            // Aufträge führt aus, wer die Verbindung hält.
            Mail::Letter { .. } | Mail::Task { .. } => Ok(Vec::new()),
        }
    }

    pub fn down(&self) {
        self.post.down();
    }

    /// Nach einem Kontowechsel hat derselbe Chat eine neue Session-Id, aber seinen Slot.
    fn hand_over(&self, l: &Letter, here: &[Running]) -> Result<(), String> {
        let same_slot = |r: &&Running| l.to.slot.is_some() && r.chat.slot == l.to.slot;
        let to = here.iter().find(|r| r.chat.id == l.to.id).or_else(|| here.iter().find(same_slot));
        deliver(to.ok_or("CHAT_GONE: this chat is no longer running.")?, &l.line(&self.command))
    }

    fn settle(&self, o: Outcome, here: &[Running]) -> io::Result<()> {
        let Some(l) = self.post.settle(&o)?.filter(|_| !o.problem.is_empty()) else { return Ok(()) };
        let Some(from) = l.from.clone() else { return Ok(()) };
        let start: String = l.text.chars().take(200).collect();
        let note = Letter {
            id: format!("{}-back", l.id),
            to: from,
            from: None,
            place: self.place,
            text: format!("Your message to \"{}\" on the {} was not delivered. {}\nIt began: {start}", l.to.title, self.place.other().name(), o.problem),
            ..l
        };
        // Ist auch der Absender fort, gibt es niemanden mehr, dem man es sagen könnte.
        let _ = self.hand_over(&note, here);
        Ok(())
    }
}
