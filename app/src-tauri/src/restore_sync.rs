//! Das Abbild der offenen Chats je Takt aus der Ansicht nachführen (`restore.rs`), samt
//! dem Ordner, in dem jede Session startete (`deck_core::start_dir`).

use std::collections::BTreeSet;

use deck_core::account_rules::resumable_session;
use deck_core::agent_flags::valid_session;
use deck_core::field::text;
use deck_core::restore::{Chat, Shell};
use deck_core::restore_plan::status_summary;
use deck_core::start_dir::start_dir;
use deck_core::view::DeckView;

use crate::deck::Deck;

impl Deck {
    /// Je Takt nach der Ansicht: das Abbild nachführen und bei Änderung schreiben.
    pub fn sync_restore(&mut self, view: &DeckView, now: f64) {
        let live = self.live_chats(view);
        let mut held: BTreeSet<String> = self.held_for_resume().into_iter().collect();
        held.extend(self.acc.moves.iter().map(|m| m.slot.clone()));
        let key = self.restore.key;
        self.restore.tracker.observe(key, live, &held, now);
        self.write_restore();
    }

    /// Die offenen Chats, wie die Ansicht sie zeigt (geparkte stehen dort noch drin).
    fn live_chats(&mut self, view: &DeckView) -> Vec<Chat> {
        let env = self.agent_env_kind();
        let has_content = |path: &str| std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() > 0);
        let mut out = Vec::new();
        for b in &view.blocks {
            for (pos, t) in b.tiles.iter().enumerate() {
                let Some((pid, created)) = self.wt.shell_of(&t.slot) else { continue };
                let shell = Shell { pid, created };
                let st = self.states.get(&t.slot);
                let field = |k: &str| st.and_then(|s| text(s.get(k))).map(String::from);
                let running = self.running_state(&t.slot);
                let flag = |k: &str| running.as_ref().and_then(|s| text(s.get(k))).map(String::from);
                // Dieselbe Session wie zuletzt: das Transcript nicht in jedem Takt ansehen.
                let known = self.restore.tracker.snapshot().chat(&t.slot).filter(|c| c.shell == Some(shell) && !c.session_id.is_empty()).map(|c| c.session_id.clone());
                let reported = field("session_id").filter(|s| valid_session(s));
                let session_id = match (known, reported) {
                    (Some(k), Some(r)) if k == r.trim() => k,
                    (known, _) => resumable_session(st, has_content).or_else(|| self.acc.sessions.get(&t.slot).cloned()).or(known).unwrap_or_default(),
                };
                out.push(Chat {
                    slot: t.slot.clone(),
                    session_id,
                    cwd: self.start_dir_of(&t.slot, Some(shell)),
                    block: b.letter.clone(),
                    pos,
                    side: self.restore.sides.get(&t.slot).copied(),
                    account: self.store.slot_accounts.get(&t.slot).cloned(),
                    model: flag("model"),
                    effort: flag("effort"),
                    mode: field("mode"),
                    env,
                    status: status_summary(field("status").as_deref()),
                    shell: Some(shell),
                    closed_at: None,
                    restoring: false,
                    kept: false,
                });
            }
        }
        out
    }

    /// Der Ordner, in dem die Session des Slots startete (`deck_core::start_dir`): dort geht
    /// sie wieder auf. `shell`: seine lebende Shell, falls er lebt.
    pub(crate) fn start_dir_of(&self, slot: &str, shell: Option<Shell>) -> Option<String> {
        let st = self.states.get(slot);
        let field = |k: &str| st.and_then(|s| text(s.get(k)));
        let sid = field("session_id").map(str::trim).filter(|s| !s.is_empty());
        let same = |c: &&Chat| c.restoring || (shell.is_some() && c.shell == shell) || sid.is_some_and(|s| c.session_id == s);
        let known = self.restore.tracker.snapshot().chat(slot).filter(same).and_then(|c| c.cwd.as_deref());
        start_dir(field("transcript"), self.restore.started_in.get(slot).map(String::as_str), known, field("cwd"))
    }

    /// Das Deck öffnete das Fenster von `slot` in `cwd` (sonst im Ordner des Blocks `win`).
    pub(crate) fn note_started_in(&mut self, slot: &str, cwd: Option<&str>, win: &str) {
        match cwd.map(String::from).or_else(|| self.wt.folder(win)) {
            Some(dir) => self.restore.started_in.insert(slot.to_string(), dir),
            None => self.restore.started_in.remove(slot),
        };
    }
}
