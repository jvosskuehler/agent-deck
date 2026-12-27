//! Eine Verbindung zum Server: aufbauen, mitlesen, was er meldet, und sagen, warum sie endete.

use std::io::{BufRead, BufReader, Write};
use std::sync::mpsc::{RecvTimeoutError, channel};

use deck_core::claude::usage_live;
use deck_core::remote::launch::EXIT_MISSING;
use deck_core::remote::proto::{SILENT_S, ToDeck, decode, encode};

use super::*;

const MISSING: &str = "REMOTE_PROGRAM_MISSING";

impl Shared {
    pub(super) fn connect(&self, remote: &Remote, deck: &str, generation: u64) -> End {
        // Je Verbindung frisch gelesen: nach einem Update des Decks liegen dort andere.
        let bundle = match Bundle::load(&self.paths.linux_dir, &self.paths.claude_dir) {
            Ok(b) => b,
            Err(e) => return End::Lost(Problem::Broken, e),
        };
        self.lock().stamp = bundle.stamp.clone();
        match self.session(remote, deck, generation, &bundle.stamp) {
            End::Lost(_, why) if why == MISSING => {
                if let Err((p, e)) = bundle.upload(&*self.ssh, &remote.host) {
                    return End::Lost(p, e);
                }
                (self.note)(format!("Server-Programme kopiert ({})", bundle.stamp));
                self.session(remote, deck, generation, &bundle.stamp)
            }
            end => end,
        }
    }

    fn session(&self, remote: &Remote, deck: &str, generation: u64, stamp: &str) -> End {
        let link = match self.ssh.open(&remote.host, &format!("{} feed", server_program(stamp))) {
            Ok(l) => l,
            Err(e) => return End::Lost(Problem::Unreachable, e),
        };
        let mirror = Mirror::open(remote, &self.paths.state_dir);
        let start = ToServer::Start { deck: deck.into(), repos_root: remote.repos_root.clone(), files: mirror.stamps(), logs: mirror.logs() };
        let costs = CostStore::open(remote, unix_now());
        let (tx, commands) = channel::<ToServer>();
        let _ = tx.send(start);
        let _ = tx.send(ToServer::Costs { seen: costs.seen() });
        {
            let mut i = self.lock();
            if i.generation != generation || i.stop {
                (link.abort)();
                return End::Cut;
            }
            if !i.accounts.is_empty() {
                let _ = tx.send(ToServer::Accounts { accounts: i.accounts.clone() });
            }
            if self.sync.is_on() {
                let _ = tx.send(ToServer::Sync { on: true });
            }
            for name in &i.slots.kills {
                let _ = tx.send(ToServer::Kill { name: name.clone() });
            }
            (i.mirror, i.out, i.abort) = (Some(mirror), Some(tx), Some(link.abort));
            i.costs = Some(costs);
            i.workers.clear();
            i.mail.clear();
            i.budget = None;
            i.titles.clear();
            i.tiles.clear();
        }
        let mut input = link.input;
        std::thread::spawn(move || {
            for m in commands {
                if input.write_all(encode(&m).as_bytes()).and_then(|()| input.flush()).is_err() {
                    return;
                }
            }
        });
        let (tx, messages) = channel();
        let output = BufReader::new(link.output);
        std::thread::spawn(move || output.lines().map_while(Result::ok).filter_map(|l| decode::<ToDeck>(&l)).all(|m| tx.send(m).is_ok()));
        let mut reason = None;
        loop {
            match messages.recv_timeout(Duration::from_secs_f64(SILENT_S as f64)) {
                Ok(m) => {
                    if !self.take(m, generation) {
                        reason = Some("REMOTE_LOG_GAP");
                        break;
                    }
                    let mut i = self.lock();
                    if i.generation == generation && !i.wanted() {
                        i.cut();
                        return End::Cut;
                    }
                }
                Err(RecvTimeoutError::Timeout) => {
                    reason = Some("REMOTE_SILENT");
                    break;
                }
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        {
            let mut i = self.lock();
            if i.generation != generation {
                return End::Cut;
            }
            i.out = None;
            if let Some(a) = i.abort.take().filter(|_| reason.is_some()) {
                a();
            }
        }
        let (code, stderr) = (link.finish)();
        match reason {
            Some(r) => End::Lost(Problem::Unreachable, r.into()),
            None if code == EXIT_MISSING => End::Lost(Problem::Broken, MISSING.into()),
            None => End::Lost(Problem::of(code, &stderr), exit_text(code, &stderr)),
        }
    }

    /// `false`: das Gemeldete passt nicht zu dem, was hier liegt.
    fn take(&self, m: ToDeck, generation: u64) -> bool {
        let mut guard = self.lock();
        let i = &mut *guard;
        if i.generation != generation {
            return true;
        }
        let Some(mirror) = &mut i.mirror else { return true };
        match m {
            ToDeck::Hello { now, .. } => {
                mirror.clock_offset = unix_now() - now;
                if i.status.link != LinkState::Up {
                    (self.note)("Server verbunden".into());
                }
                i.status.link = LinkState::Up;
                i.links += 1;
                self.send_budget(i);
                self.send_titles(i);
                self.send_tiles(i);
                self.sync.tell(Event::Up);
            }
            // Ohne Slot liest es niemand; beim Anhängen kommt alles noch einmal.
            ToDeck::File { name, file, stamp, text } => {
                if let Some(slot) = i.slots.slot_of(&name) {
                    mirror.state(&name, slot, &file, &stamp, &text);
                }
            }
            ToDeck::Gone { name, file } => mirror.gone(&name, i.slots.slot_of(&name), &file),
            ToDeck::Log { path, off, text } => return mirror.log(&path, off, &text),
            ToDeck::Live { sessions } => {
                i.runs_as = sessions.iter().map(|s| (s.name.clone(), s.account.clone())).collect();
                let live: Vec<(String, String)> = sessions.into_iter().map(|s| (s.name, s.session_id)).collect();
                if i.slots.sync(&live) {
                    self.save(i);
                }
            }
            ToDeck::Head { dir, head } => mirror.head(&dir, &head),
            ToDeck::Repos { root, dirs } => mirror.repos(&root, &dirs),
            ToDeck::Killed { name } => {
                mirror.forget(&name);
                i.slots.killed(&name);
                self.save(i);
            }
            ToDeck::Logins { accounts } => i.status.logins = accounts,
            ToDeck::Usage { account, text } => {
                let live = serde_json::from_str(&text).ok().as_ref().and_then(usage_live::Live::parse);
                if let Some(mut live) = live.filter(|_| i.accounts.iter().any(|a| a.id == account)) {
                    live.ts += mirror.clock_offset;
                    if let Err(e) = usage_live::write(&self.paths.state_dir, &account, live) {
                        (self.note)(format!("REMOTE_USAGE_UNSAVED: {:?}", e.kind()));
                    }
                }
            }
            ToDeck::Costs { pieces } => {
                if let Some(Err(e)) = i.costs.as_mut().map(|c| c.take(pieces, unix_now())) {
                    (self.note)(format!("REMOTE_COSTS_UNSAVED: {:?}", e.kind()));
                    return false;
                }
            }
            ToDeck::Workers { all } => i.workers = all,
            ToDeck::Memories { stamp } => self.sync.tell(Event::Memories(stamp)),
            ToDeck::Ask { ask } => self.sync.tell(Event::Ask(ask)),
            ToDeck::Out { repos } => self.sync.tell(Event::Out(repos)),
            ToDeck::Ports { all } => self.sync.tell(Event::Ports(all)),
            ToDeck::Mail { mail } => i.mail.push(mail),
            ToDeck::Note { text } => (self.note)(format!("Server: {text}")),
            ToDeck::Ping => {
                mirror.save();
                self.send_budget(i);
                self.send_titles(i);
                self.send_tiles(i);
            }
        }
        true
    }
}
