//! Die Brücke zwischen den Chats über diese Verbindung. Ein eigener Thread: Zustellen wartet
//! auf fremde Prozesse, das darf weder das Mitlesen noch die Sperre aufhalten.

use std::io;

use deck_core::chats::exchange::{Exchange, Mail};
use deck_core::chats::post::Post;
use deck_core::chats::{DIR, Place};

use super::*;
use crate::chats::{Lines, command};

const EVERY: Duration = Duration::from_secs(1);

impl Shared {
    pub(super) fn serve_chats(&self) {
        let (mut lines, mut end, mut failed) = (Lines::default(), None::<(u64, Exchange)>, false);
        loop {
            let (link, mail) = {
                let mut i = self.lock();
                if i.stop {
                    break;
                }
                let up = i.status.link == LinkState::Up && i.out.is_some();
                (up.then_some(i.links), std::mem::take(&mut i.mail))
            };
            match link {
                Some(n) => {
                    if end.as_ref().is_none_or(|(of, _)| *of != n) {
                        let bin = self.paths.linux_dir.parent().map(command);
                        end = Some((n, Exchange::new(Post::new(self.paths.app_dir.join(DIR)), Place::Laptop, bin)));
                    }
                    let Some((_, e)) = &mut end else { continue };
                    let done = self.exchange(e, &mut lines, mail);
                    // Nur Wechsel melden, nicht jede Sekunde.
                    if let Err(e) = &done
                        && !failed
                    {
                        (self.note)(format!("CHAT_POST_FAILED: {:?}", e.kind()));
                    }
                    failed = done.is_err();
                }
                None => {
                    if let Some((_, e)) = end.take() {
                        e.down();
                    }
                }
            }
            std::thread::sleep(EVERY);
        }
        if let Some((_, e)) = end {
            e.down();
        }
    }

    fn exchange(&self, e: &mut Exchange, lines: &mut Lines, mail: Vec<Mail>) -> io::Result<()> {
        let here = lines.here(&self.paths.claude_dir, &self.paths.state_dir);
        let mut out = Vec::new();
        for m in mail {
            out.extend(e.take(m, &here)?);
        }
        out.extend(e.tick(&here, unix_now())?);
        let i = self.lock();
        out.into_iter().for_each(|mail| i.send(ToServer::Mail { mail }));
        Ok(())
    }
}
