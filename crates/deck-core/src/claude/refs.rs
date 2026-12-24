//! Ticket- und PR-Nummer aus einem Chat lesen: reine Regex, kein Modell.
//!
//! Das ist die SCHWÄCHSTE Quelle für den Bezug einer Kachel; zugewiesenes Ticket,
//! Branch, worktree-Ordner, der PR aus der Statuszeile und der Sessiontitel gehen vor
//! (`ref_sources.rs`). Hier wird nur geraten, und das Raten lag früher oft daneben
//! (Nov. 2026): Antworten des Agenten mit Ticket-Listen (Sprint-Übersicht,
//! Aufräum-Bericht) schlugen die eine Nennung im Auftrag. Darum jetzt:
//!
//! * der ERSTE getippte Auftrag wiegt am meisten, weitere Nachrichten des Nutzers
//!   weniger, Antworten des Agenten am wenigsten und je Antwort höchstens einmal;
//! * eine Antwort, die viele verschiedene Keys nennt, ist eine Übersicht und zählt nicht;
//! * was NUR der Agent sagt, braucht mehrere Antworten.
//!
//! Das zweite Problem sind Falsch-Positive: eine Zahl mit Raute ist noch kein Pull
//! Request, ein Wort mit Bindestrich noch kein Jira-Key (`KEY_STOP`).
//!
//! Die Python-Muster benutzen Lookbehind und Lookahead, die die `regex`-Crate nicht
//! kennt. `find_with` prüft sie darum von Hand an den Rändern jedes Treffers und sucht
//! bei einem Fehlschlag ab dem nächsten Zeichen weiter, genau wie Pythons Engine. Das
//! ist für diese Muster gleichwertig: ob der Lookahead hält, hängt nur am Ziffernlauf
//! und nicht am gewählten Pfad.

use std::sync::LazyLock;

use regex::{Captures, Regex};

use crate::text::chars_before;

/// Ein Gesprächszug: (Rolle, Text). Nur getippte Nachrichten (`user`) und Antworttext
/// (`assistant`), siehe `summarize::extract_turns`.
pub type Turn = (String, String);

pub(crate) static KEY_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"([A-Z][A-Z0-9]{1,9})-(\d{1,6})").expect("KEY_RE"));

/// Technik-Kürzel, die wie ein Jira-Key aussehen (UTF-8, SHA-256, CVE-2021 …). Ein
/// Treffer auf das konfigurierte Projekt wird nie gefiltert.
pub(crate) const KEY_STOP: &[&str] = &[
    "UTF", "UTF8", "ISO", "RFC", "CVE", "CWE", "SHA", "MD5", "AES", "RSA", "TLS", "SSL", "HTTP", "HTTPS", "IP", "IPV",
    "EN", "DIN", "IEC", "IEEE", "ANSI", "ASCII", "CP", "WIN", "MACOS", "OSX", "GPT", "LLAMA", "NODE", "PY", "ES", "PEP",
    "PHP", "NET", "UUID", "URL", "URI", "SQL", "XML", "HTML", "CSS", "JSON", "YAML", "TOML", "CSV", "PDF", "PNG", "JPG",
    "JPEG", "SVG", "GIF", "MP3", "MP4", "RGB", "RGBA", "ARGB", "HSL", "HSV", "CMYK", "DPI", "PPI", "PX", "EM", "REM",
    "VW", "VH", "FPS", "HZ", "KHZ", "MHZ", "GHZ", "KB", "MB", "GB", "TB", "MS", "NS", "SEC", "MIN", "UTC", "GMT", "CET",
    "CEST", "CPU", "GPU", "RAM", "SSD", "HDD", "USB", "PCI", "SATA", "LTS", "EOL", "EOF", "LF", "CRLF", "BOM", "REV",
    "VER", "V", "N", "X", "Y", "Z", "K", "M", "PART", "STEP", "PHASE", "TIER", "TOP", "LEVEL", "COVID", "SARS", "RC",
];

/// Wörter, nach denen eine bloße Nummer als Ticket zählt bzw. die einen Key-Treffer
/// glaubwürdiger machen.
const CTX_WORDS: [&str; 7] = ["ticket", "issue", "jira", "bug", "story", "vorgang", "karte"];

static NUM_CTX_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(r"(?i)(?:{})s?\b[\s:#/-]*#?(\d{{2,6}})", CTX_WORDS.join("|"))).expect("NUM_CTX_RE")
});

pub(crate) static PR_URL_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:github\.com/[^\s/]+/[^\s/]+/pull/|/-/merge_requests/)(\d{1,6})").expect("PR_URL_RE")
});
pub(crate) static PR_CTX_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:pull[\s_-]?requests?|merge[\s_-]?requests?|prs?|mrs?)\b[\s:#/_-]*#?(\d{1,6})")
        .expect("PR_CTX_RE")
});
static HASH_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"#(\d{1,6})").expect("HASH_RE"));

/// Vor einem bloßen `#42` heißt das: KEIN Pull Request.
const HASH_NOT_PR: [&str; 11] =
    ["issue", "ticket", "jira", "zeile", "line", "seite", "page", "kommentar", "comment", "spalte", "column"];

pub(crate) fn key_boundary(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-'
}

/// Alle Treffer von `re` in `text`, bei denen `before(zeichen davor)` und
/// `after(zeichen danach)` halten (`None` = Textrand). Ersetzt `(?<!…)` und `(?!…)`.
pub(crate) fn find_with<'t>(
    re: &Regex,
    text: &'t str,
    before: impl Fn(Option<char>) -> bool,
    after: impl Fn(Option<char>) -> bool,
) -> Vec<Captures<'t>> {
    let mut out = Vec::new();
    let mut pos = 0;
    while pos <= text.len() {
        let Some(c) = re.captures_at(text, pos) else { break };
        let m = c.get(0).expect("Gesamttreffer");
        let prev = text[..m.start()].chars().next_back();
        let next = text[m.end()..].chars().next();
        if before(prev) && after(next) {
            pos = m.end();
            out.push(c);
        } else {
            pos = m.start() + text[m.start()..].chars().next().map_or(1, char::len_utf8);
        }
    }
    out
}

static DIGIT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\d$").expect("DIGIT"));

/// `\d` in Python: Unicode-Dezimalziffer (nicht jede Zahl wie `²`).
fn is_decimal(c: char) -> bool {
    c.is_ascii_digit() || (!c.is_ascii() && DIGIT.is_match(c.encode_utf8(&mut [0; 4])))
}

/// `(?!\d)`.
pub(crate) fn no_digit(c: Option<char>) -> bool {
    !c.is_some_and(is_decimal)
}

fn lower_before(text: &str, pos: usize) -> String {
    chars_before(text, pos, 24).to_lowercase()
}

/// Steht kurz VOR der Fundstelle ein Wort wie „Ticket“?
fn has_ctx(text: &str, pos: usize) -> bool {
    let before = lower_before(text, pos);
    CTX_WORDS.iter().any(|w| before.contains(w))
}

/// Punkte je Kandidat in Einfüge-Reihenfolge: (Key, Punkte, letzter Zug-Index).
#[derive(Debug, Default)]
struct Hits(Vec<(String, i64, usize)>);

impl Hits {
    fn bump(&mut self, key: String, weight: i64, idx: usize) {
        match self.0.iter_mut().find(|(k, _, _)| *k == key) {
            Some(rec) => {
                rec.1 += weight;
                rec.2 = idx;
            }
            None => self.0.push((key, weight, idx)),
        }
    }

    /// Meiste Punkte, bei Gleichstand der zuletzt erwähnte (bei völligem Gleichstand
    /// der zuerst gefundene, wie Pythons `max`). Unter `min_score` → leer.
    fn best(&self, min_score: i64, counts: impl Fn(&str, i64) -> bool) -> String {
        let mut best: Option<&(String, i64, usize)> = None;
        for h in self.0.iter().filter(|(k, score, _)| counts(k, *score)) {
            if best.is_none_or(|b| (h.1, h.2) > (b.1, b.2)) {
                best = Some(h);
            }
        }
        best.filter(|b| b.1 >= min_score).map(|b| b.0.clone()).unwrap_or_default()
    }
}

/// Gewicht eines Keys im ersten getippten Auftrag.
const FIRST_USER_W: i64 = 10;
/// … in jeder weiteren Nachricht des Nutzers.
const USER_W: i64 = 3;
/// Nennt eine Antwort so viele verschiedene Keys, ist sie eine Übersicht.
const LIST_KEYS: usize = 3;
/// Nennt nur der Agent einen Key, muss er es in so vielen Antworten tun.
const ASSISTANT_ONLY_MIN: i64 = 4;

/// Das konfigurierte Jira-Projekt mit seinen Mustern, einmal übersetzt.
#[derive(Debug)]
struct Project {
    key: String,
    /// `None` ohne Projekt.
    res: Option<(Regex, Regex)>,
}

impl Project {
    fn new(project: Option<&str>) -> Project {
        let key = project.unwrap_or("").trim().to_uppercase();
        let res = (!key.is_empty()).then(|| {
            let esc = regex::escape(&key);
            let own = Regex::new(&format!(r"(?i){esc}-(\d{{1,6}})")).expect("proj_re");
            let spoken = Regex::new(&format!(r"(?i){esc}[a-z]*[ \t:]+#?(\d{{2,6}})")).expect("spoken");
            (own, spoken)
        });
        Project { key, res }
    }
}

/// Die Keys eines Zuges, je Key einmal: (Key, gehört zum konfigurierten Projekt).
fn turn_keys(text: &str, project: &Project, user: bool) -> Vec<(String, bool)> {
    let proj = project.key.as_str();
    let mut out: Vec<(String, bool)> = Vec::new();
    let mut add = |k: String, own: bool| {
        if !out.iter().any(|(x, _)| *x == k) {
            out.push((k, own));
        }
    };
    for c in find_with(&KEY_RE, text, |p| !p.is_some_and(key_boundary), no_digit) {
        let (pre, num) = (&c[1], &c[2]);
        if KEY_STOP.contains(&pre) && pre != proj {
            continue;
        }
        if num.chars().count() < 2 && !has_ctx(text, c.get(0).expect("Treffer").start()) {
            continue; // einstellig nur mit „Ticket …“ davor (sonst UTF-8 & Co.)
        }
        add(format!("{pre}-{num}"), pre == proj);
    }
    let Some((own_re, spoken)) = &project.res else { return out };
    for c in find_with(own_re, text, |p| !p.is_some_and(key_boundary), no_digit) {
        add(format!("{proj}-{}", &c[1]), true);
    }
    if user {
        // „Ticket 2701“ und diktiert „DEMOPROJEKT 4112“ (die Spracheingabe macht aus dem
        // Key das ganze Wort): nur in getippten Nachrichten, in Antworten stehen Links
        // wie `issues/24384`.
        for c in find_with(&NUM_CTX_RE, text, |_| true, no_digit) {
            add(format!("{proj}-{}", &c[1]), true);
        }
        for c in find_with(spoken, text, |p| !p.is_some_and(char::is_alphanumeric), no_digit) {
            add(format!("{proj}-{}", &c[1]), true);
        }
    }
    out
}

/// Ticket und PR eines Gesprächs, Zug für Zug gezählt: so muss ein wachsender Chat nicht
/// jedes Mal von vorn gelesen werden.
///
/// Ticket: der erste getippte Auftrag wiegt [`FIRST_USER_W`], jede weitere Nachricht des
/// Nutzers [`USER_W`] (ein Key des konfigurierten Projekts darin doppelt), jede Antwort des
/// Agenten 1 je Key. Antworten mit [`LIST_KEYS`] oder mehr Keys zählen nicht, ein Key, den
/// nur der Agent nennt, braucht [`ASSISTANT_ONLY_MIN`] Antworten. Bei Gleichstand gewinnt
/// der zuletzt erwähnte.
#[derive(Debug)]
pub struct RefTally {
    project: Project,
    tickets: Hits,
    by_user: Vec<String>,
    first_user: bool,
    prs: Hits,
    turns: usize,
}

impl RefTally {
    pub fn new(project: Option<&str>) -> RefTally {
        RefTally { project: Project::new(project), tickets: Hits::default(), by_user: Vec::new(), first_user: true, prs: Hits::default(), turns: 0 }
    }

    pub fn add(&mut self, (role, text): &Turn) {
        let idx = self.turns;
        self.turns += 1;
        if text.is_empty() {
            return;
        }
        let user = role == "user";
        self.add_tickets(text, user, idx);
        self.add_prs(text, if user { 2 } else { 1 }, idx);
    }

    fn add_tickets(&mut self, text: &str, user: bool, idx: usize) {
        let keys = turn_keys(text, &self.project, user);
        if user {
            let w = if self.first_user { FIRST_USER_W } else { USER_W };
            self.first_user = false;
            for (k, own) in keys {
                self.tickets.bump(k.clone(), if own { w * 2 } else { w }, idx);
                if !self.by_user.contains(&k) {
                    self.by_user.push(k);
                }
            }
        } else if keys.len() < LIST_KEYS {
            for (k, _) in keys {
                self.tickets.bump(k, 1, idx);
            }
        }
    }

    /// Härtere Schwelle als beim Ticket: ein EINZELNES `#62` reicht nicht, „PR #62“ vom
    /// Nutzer oder eine PR-URL schon.
    fn add_prs(&mut self, text: &str, w: i64, idx: usize) {
        for c in find_with(&PR_URL_RE, text, |_| true, no_digit) {
            self.prs.bump(c[1].to_string(), w * 3, idx);
        }
        for c in find_with(&PR_CTX_RE, text, |_| true, no_digit) {
            self.prs.bump(c[1].to_string(), w * 2, idx);
        }
        let hash_before = |p: Option<char>| !p.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == '#');
        let hash_after = |n: Option<char>| !n.is_some_and(|c| c.is_ascii_alphanumeric());
        for c in find_with(&HASH_RE, text, hash_before, hash_after) {
            let before = lower_before(text, c.get(0).expect("Treffer").start());
            if HASH_NOT_PR.iter().any(|w| before.contains(w)) {
                continue; // „Issue #42“ / „Zeile #42“ ist kein PR
            }
            self.prs.bump(c[1].to_string(), w, idx);
        }
    }

    /// Die Ticket-ID, um die es geht (leer = keine); unter `min_score` bleibt es leer.
    pub fn ticket(&self, min_score: i64) -> String {
        self.tickets.best(min_score, |k, score| score >= ASSISTANT_ONLY_MIN || self.by_user.iter().any(|u| u == k))
    }

    /// Die Pull-/Merge-Request-Nummer als reine Zahl (leer = keine).
    pub fn pr(&self, min_score: i64) -> String {
        self.prs.best(min_score, |_, _| true)
    }

    pub fn refs(&self) -> Refs {
        Refs { ticket: self.ticket(2), pr: self.pr(3), ..Refs::default() }
    }
}

fn tally(turns: &[Turn], project: Option<&str>) -> RefTally {
    let mut t = RefTally::new(project);
    turns.iter().for_each(|turn| t.add(turn));
    t
}

/// [`RefTally::ticket`] über ein ganzes Gespräch.
pub fn find_ticket(turns: &[Turn], project: Option<&str>, min_score: i64) -> String {
    tally(turns, project).ticket(min_score)
}

/// [`RefTally::pr`] über ein ganzes Gespräch.
pub fn find_pr(turns: &[Turn], min_score: i64) -> String {
    tally(turns, None).pr(min_score)
}

/// Ticket UND PR in einem Durchgang. Beides kann gleichzeitig gelten.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Refs {
    pub ticket: String,
    pub pr: String,
    /// Der worktree, in dem der Agent laut seinen Werkzeugaufrufen arbeitet
    /// (`worktree_use.rs`); leer = keiner. Kein Raten aus dem Text, darum stärker als
    /// `ticket` (`ref_sources.rs`).
    pub worktree: String,
    /// Dort wurde geschrieben (Edit, Write, Commit), nicht nur gelesen.
    pub worktree_writes: bool,
}

pub fn find_refs(turns: &[Turn], project: Option<&str>) -> Refs {
    tally(turns, project).refs()
}
