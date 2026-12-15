//! Ticket und PR einer Kachel aus mehreren Quellen, die stärkste gewinnt.
//!
//! Früher kam beides fast nur aus dem Chat (Regex über das Transcript) und lag oft
//! daneben: der Chat nennt viele Tickets, der Agent arbeitet an einem. Was sicher ist,
//! steht woanders. Darum feste Reihenfolge, stärkste zuerst:
//!
//! Ticket: 1. von Hand zugewiesen (Kontextmenü) bzw. danach vom Agenten gemeldet
//! (`.ticket`), 2. git-Branch im Ordner des Agenten (`feature/DEMO-4116`, `4116-ui`),
//! 3. worktree-Ordner des cwd (`Repos/wt/4116-ui`), 4. der worktree, in dem der Agent
//! laut seinen Werkzeugaufrufen arbeitet (`claude::worktree_use`; Ordnername, sonst
//! dessen Branch), 5. Sessiontitel, 6. Chat.
//! PR: 1. was Claude Code selbst meldet (`pr` in `live.json`, maßgeblich), 2. Titel.
//! Aus dem Chat wird KEIN PR geraten: seit Claude Code den PR meldet, war das nur
//! Rauschen (Beispielnummern aus Entwürfen, fremde PRs aus Übersichten).
//!
//! Titel und Chat sind geraten: die Kachel zeigt sie gedimmt (`RefView::detected`),
//! ebenso ein worktree, der nur gelesen und nie beschrieben wurde.
//! Branch und Ordner lesen sich aus Dateien; das tut die App (`git_head.rs` mit
//! Cache), hier kommt nur das Ergebnis an.

use std::sync::LazyLock;

use regex::Regex;

use crate::binding::jira_key;
use crate::claude::refs::{KEY_STOP, PR_CTX_RE, PR_URL_RE, Refs, find_ticket, find_with, no_digit};
use crate::i18n::Lang;
use crate::text::take_chars;
use crate::view::{RefSource, RefView};

/// So viele Zeichen hat das Ticket auf der Karte höchstens („DEMO-4116“ = 9).
pub const TICKET_MAX_CHARS: usize = 14;

/// Was über eine Kachel bekannt ist, in der Reihenfolge der Quellen.
#[derive(Debug, Clone, Copy, Default)]
pub struct RefEvidence<'a> {
    /// Zugewiesenes (`tickets.json`) oder danach gemeldetes Ticket (`<slot>.ticket`).
    pub assigned: Option<&'a str>,
    /// Branches der Ordner des Agenten, wichtigster zuerst.
    pub branches: &'a [String],
    /// Ordner des Agenten (`ref_dirs`), wichtigster zuerst.
    pub dirs: &'a [String],
    /// PR-Nummer aus der Statuszeile (`live.json` `pr.number`).
    pub statusline_pr: Option<u64>,
    /// Sessiontitel (`live.json` `session_name`).
    pub title: Option<&'a str>,
    /// Im Chat Erratenes, samt worktree aus den Werkzeugaufrufen (`Refs::worktree`).
    pub chat: Option<&'a Refs>,
    /// Branch des worktree aus den Werkzeugaufrufen (für Namen ohne Nummer).
    pub worktree_branch: Option<&'a str>,
    /// Projektkürzel (von einer Erweiterung, sonst leer): macht aus `4116` `ABC-4116`. Leer
    /// zählt nur ein ausgeschriebener Key wie `ABC-123`.
    pub prefix: &'a str,
}

/// Die Ordner, in denen ein Agent arbeitet, wichtigster zuerst und ohne Doppelte: der
/// gemeldete worktree (`<slot>.worktree`), der aktuelle Ordner aus der Statuszeile
/// (`live.json` `cwd`), das cwd der Hooks (`<slot>.json`).
pub fn ref_dirs(worktree: Option<&str>, live_cwd: Option<&str>, state_cwd: Option<&str>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for d in [worktree, live_cwd, state_cwd].into_iter().flatten().map(str::trim) {
        if !d.is_empty() && !out.iter().any(|o| o == d) {
            out.push(d.to_string());
        }
    }
    out
}

static NAME_KEY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"([A-Za-z][A-Za-z0-9]{1,9})-(\d{1,6})").expect("NAME_KEY"));
static LEADING_NUM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(\d{2,6})(?:[-_][A-Za-z].*)?$").expect("LEADING_NUM"));

/// Ein Jira-Key in einem Branch- oder Ordnernamen. Das konfigurierte Projekt gilt in
/// jeder Schreibweise (`ticket/demo-4116`, so baut das Deck selbst Branches); fremde
/// Projekte nur groß geschrieben (`feature/CS-231`) oder mit `lenient`, damit
/// `hotfix/login-2` oder `node-18` kein Ticket wird.
fn key_in_name(name: &str, prefix: &str, lenient: bool) -> Option<String> {
    let mut other = None;
    for c in find_with(&NAME_KEY, name, |p| !p.is_some_and(|c| c.is_ascii_alphanumeric()), no_digit) {
        let (raw, num) = (&c[1], &c[2]);
        let pre = raw.to_uppercase();
        if !prefix.is_empty() && pre == prefix {
            return Some(format!("{pre}-{num}"));
        }
        let upper = raw.chars().all(|ch| !ch.is_ascii_lowercase());
        if other.is_none() && (lenient || upper) && !KEY_STOP.contains(&pre.as_str()) && num.len() >= 2 {
            other = Some(format!("{pre}-{num}"));
        }
    }
    other
}

/// Eine führende Nummer (`4116-ui`, `4116`) mit dem Projekt davor. Ein Datum
/// (`2026-11-09`) ist keine: nach dem Bindestrich muss ein Buchstabe kommen.
fn number_in_name(name: &str, prefix: &str) -> Option<String> {
    if prefix.is_empty() {
        return None;
    }
    let c = LEADING_NUM.captures(name)?;
    Some(format!("{prefix}-{}", &c[1]))
}

/// Ticket aus einem Branch: `feature/DEMO-4116-x`, `ticket/demo-4116`, `4116-taskbar`.
pub fn ticket_from_branch(branch: &str, prefix: &str) -> Option<String> {
    let prefix = prefix.trim().to_uppercase();
    let lenient = branch.starts_with(crate::config::TICKET_BRANCH_PREFIX);
    key_in_name(branch, &prefix, lenient).or_else(|| branch.split('/').find_map(|seg| number_in_name(seg, &prefix)))
}

/// Die Namen der worktree-Ordner in einem Pfad, flachster zuerst: der Teil unter `wt` oder
/// `worktrees`, ein Ordner `wt-<name>` und der Teil unter `<repo>.wt`. Den letzten legt
/// das Deck selbst an (`prompts::TICKET_PROMPT`, Slug klein geschrieben): er zählt darum
/// nachsichtig wie ein Branch `ticket/…` (`true`).
fn worktree_names(dir: &str) -> Vec<(&str, bool)> {
    let parts: Vec<&str> = dir.split(['/', '\\']).filter(|p| !p.is_empty()).collect();
    let mut names = Vec::new();
    for (i, p) in parts.iter().enumerate() {
        let low = p.to_lowercase();
        let next = parts.get(i + 1).copied();
        if let (true, Some(n)) = (low == "wt" || low == "worktrees", next) {
            names.push((n, false));
        } else if let (true, Some(n)) = (low.len() > 3 && low.ends_with(".wt"), next) {
            names.push((n, true));
        } else if let Some(rest) = low.strip_prefix("wt-") {
            names.push((&p[p.len() - rest.len()..], false));
        }
    }
    names
}

/// Ticket aus dem Ordner: der Teil unter `wt` (`Repos/wt/4116-ui`), ein Ordner
/// `wt-4116-ui`, ein worktree von Claude Code (`.claude/worktrees/demo-4116`) oder einer
/// des Decks (`repo.wt/demo-4116`). Der tiefste passende Teil gewinnt.
pub fn ticket_from_folder(dir: &str, prefix: &str) -> Option<String> {
    let prefix = prefix.trim().to_uppercase();
    worktree_names(dir).iter().rev().find_map(|(n, deck)| key_in_name(n, &prefix, *deck).or_else(|| number_in_name(n, &prefix)))
}

/// Wie [`ticket_from_folder`], ohne Projektkürzel aber mit der bloßen Nummer
/// (`wt/4116-ui` → `4116`): für Auswertungen, die Tickets nur auseinanderhalten müssen.
/// Ein ausgedachter Key wäre schlimmer als die Nummer.
pub fn ticket_or_number_from_folder(dir: &str, prefix: &str) -> Option<String> {
    ticket_from_folder(dir, prefix).or_else(|| {
        let bare = prefix.trim().is_empty();
        bare.then(|| worktree_names(dir).iter().rev().find_map(|(n, _)| LEADING_NUM.captures(n).map(|c| c[1].to_string())))?
    })
}

/// Ticket aus dem Sessiontitel, mit denselben Regeln wie eine getippte Nachricht.
pub fn ticket_from_title(title: &str, prefix: &str) -> Option<String> {
    let t = find_ticket(&[("user".into(), title.to_string())], Some(prefix), 2);
    (!t.is_empty()).then_some(t)
}

/// PR aus dem Sessiontitel: nur mit „PR“ davor oder als PR-Link, eine bloße `#12` kann
/// ebenso ein Issue sein.
pub fn pr_from_title(title: &str) -> Option<String> {
    let url = find_with(&PR_URL_RE, title, |_| true, no_digit).into_iter().next();
    let ctx = || find_with(&PR_CTX_RE, title, |_| true, no_digit).into_iter().next();
    url.or_else(ctx).map(|c| c[1].to_string())
}

/// Herkunft als Wort für den Tooltip.
pub fn origin_word(source: RefSource, lang: Lang) -> &'static str {
    match source {
        RefSource::Assigned => lang.l("zugewiesen", "assigned"),
        RefSource::Branch => "Branch",
        RefSource::Folder => lang.l("Ordner", "folder"),
        RefSource::Worktree => "Worktree",
        RefSource::Statusline => "Claude Code",
        RefSource::Title => lang.l("Titel", "title"),
        RefSource::Chat => "Chat",
    }
}

fn ref_view(text: String, source: RefSource, detected: bool, lang: Lang) -> RefView {
    let text = if text.chars().count() > TICKET_MAX_CHARS { format!("{}…", take_chars(&text, TICKET_MAX_CHARS - 1)) } else { text };
    RefView { text, source, detected, origin: origin_word(source, lang).into() }
}

/// Ticket aus dem worktree der Werkzeugaufrufe: erst sein Name, sonst sein Branch.
fn ticket_from_worktree(ev: &RefEvidence, prefix: &str) -> Option<String> {
    let dir = ev.chat.map(|r| r.worktree.trim()).filter(|d| !d.is_empty())?;
    ticket_from_folder(dir, prefix).or_else(|| ev.worktree_branch.and_then(|b| ticket_from_branch(b, prefix)))
}

/// Das Ticket der Kachel, aus der stärksten Quelle, die eins hat.
pub fn pick_ticket(ev: &RefEvidence, lang: Lang) -> Option<RefView> {
    let prefix = ev.prefix.trim();
    let nonempty = |s: Option<&str>| s.map(str::trim).filter(|s| !s.is_empty()).map(String::from);
    let found = nonempty(ev.assigned)
        .map(|a| (jira_key(&a, Some(prefix)), RefSource::Assigned))
        .or_else(|| ev.branches.iter().find_map(|b| ticket_from_branch(b, prefix)).map(|t| (t, RefSource::Branch)))
        .or_else(|| ev.dirs.iter().find_map(|d| ticket_from_folder(d, prefix)).map(|t| (t, RefSource::Folder)))
        .or_else(|| ticket_from_worktree(ev, prefix).map(|t| (t, RefSource::Worktree)))
        .or_else(|| ev.title.and_then(|t| ticket_from_title(t, prefix)).map(|t| (t, RefSource::Title)))
        .or_else(|| nonempty(ev.chat.map(|r| r.ticket.as_str())).map(|t| (t, RefSource::Chat)));
    // Ein worktree, der nur gelesen wurde, ist ein Hinweis, kein Beleg.
    let reads_only = !ev.chat.is_some_and(|r| r.worktree_writes);
    found.map(|(text, source)| {
        let detected = match source {
            RefSource::Title | RefSource::Chat => true,
            RefSource::Worktree => reads_only,
            _ => false,
        };
        ref_view(text, source, detected, lang)
    })
}

/// Der PR der Kachel als „#347“.
pub fn pick_pr(ev: &RefEvidence, lang: Lang) -> Option<RefView> {
    let found = ev
        .statusline_pr
        .map(|n| (n.to_string(), RefSource::Statusline))
        .or_else(|| ev.title.and_then(pr_from_title).map(|p| (p, RefSource::Title)));
    found.map(|(n, source)| ref_view(format!("#{n}"), source, matches!(source, RefSource::Title), lang))
}
