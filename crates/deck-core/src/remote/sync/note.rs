//! Die Regel, die Claude auf dem Server über seine Umgebung bekommt. Die Regeln des Laptops
//! gelten dort wörtlich weiter und nennen Pfade und Programme von Windows.

use super::ask::COMMAND;
use super::super::Remote;
use crate::claude::summarize::enc_cwd;

/// Unter `~/.claude/rules`: die lädt Claude Code in jeder Session.
pub const FILE: &str = "agent-deck-server.md";

pub fn text(home: &str, local_root: &str, remote: &Remote, left: &[String]) -> String {
    let (root, there) = (local_root.trim_end_matches(['\\', '/']), &remote.repos_root);
    let hooks = if left.is_empty() { String::new() } else { format!("- Hooks that only run on the laptop: {}.\n", left.join(", ")) };
    format!(
        "# You are on the server, not on the laptop\n\n\
         Written by Agent Deck, do not edit. The other rules come from the user's Windows laptop and still apply; translate paths and tools as follows.\n\n\
         - This machine runs Linux. `{home}` is `{home_there}` here, `{root}` is `{there}`.\n\
         - Memory folders named `{enc}…` on the laptop are named `{enc_there}…` here. Memories, rules, skills and settings are synchronised by themselves. Rules, skills and settings can only be changed on the laptop; memories on both sides.\n\
         - Projects: main checkouts follow origin. Work that exists only on the laptop (worktrees, branches not pushed, uncommitted changes) is fetched on request: `{COMMAND} list` shows every checkout there, `{COMMAND} checkout wt/<name>` brings one here. Before you continue existing work or start a ticket that may already have a worktree, look there first.\n\
         - Your own work goes back by itself: every branch with commits or changes that only exist here appears in the same repository on the laptop as `server/<branch>`. Never push just for that.\n\
         - A web server you start opens on the laptop under the same `http://localhost:<port>`, so the user can look at it. For a port of a container run `{COMMAND} port <port>` first.\n\
         - Only on the laptop: Windows programs, Outlook, the user's signed-in browser, files outside `{root}`, and tools whose path does not exist here. If a task needs one of them, start a worker on the laptop with `deck-chat worker` or write to a chat there with `deck-chat send`. If the laptop is not connected, say so and ask the user to run that part in a chat on the laptop. Do not build a replacement.\n\
         {hooks}",
        home = home.trim_end_matches(['\\', '/']),
        home_there = remote.home,
        enc = enc_cwd(root),
        enc_there = enc_cwd(there),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rule_translates_the_paths_of_both_sides() {
        let r = Remote { repos_root: "/home/j/Repos".into(), home: "/home/j".into(), ..Default::default() };
        let t = text(r"C:\Users\Jö\", r"C:\Users\Jö\Repos", &r, &["Stop: laut.ps1".into()]);
        for part in [r"`C:\Users\Jö` is `/home/j`", r"`C:\Users\Jö\Repos` is `/home/j/Repos`", "`C--Users-J--Repos…`", "`-home-j-Repos…`", "deck-laptop checkout", "Stop: laut.ps1"] {
            assert!(t.contains(part), "{part}\n{t}");
        }
        assert!(!text("C:\\x", "C:\\x\\r", &r, &[]).contains("Hooks that"));
    }
}
