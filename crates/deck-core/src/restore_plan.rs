//! Chats nach einem Neustart wiederherstellen: wer zurückkommt, und in welcher Folge.
//!
//! Beim Start des Decks entscheidet [`decide`] über jeden Chat des Abbilds
//! (`crate::restore`). Zurück kommt ein Chat, dessen Shell tot ist und zu einer früheren
//! Sitzung von Windows gehörte: neuer Systemstart (auch nach Stromausfall oder Absturz),
//! neue Anmeldung (Herunterfahren mit Schnellstart behält die Startzeit) oder eine Shell,
//! die vor der jetzigen Anmeldung gestartet war. Startet nur das Deck neu, leben die
//! Fenster noch, und es kommt nichts doppelt; tote Chats derselben Sitzung hat der Nutzer
//! geschlossen, während das Deck nicht lief, und sie bleiben zu (wie `Verdict::AtStart`).
//!
//! Geöffnet wird einer nach dem anderen ([`Queue`]): der nächste erst, wenn die Shell des
//! vorigen lebt, und mit Abstand. Zwölf Fenster auf einmal wären ein Gewitter aus Vorhängen.

use crate::crash_resume::{self, Pending};
use crate::i18n::Lang;
use crate::prompt_cache::WORKING;
use crate::restore::{Chat, Env, SessionKey, Shell, Snapshot};

/// So lange nach dem Start des Decks wartet das erste Fenster (Anmeldung, Autostart).
pub const START_DELAY_S: f64 = 4.0;
/// Mindestabstand zwischen zwei Starts.
pub const GAP_S: f64 = 1.5;
/// So lange nach dem Aufgehen wird geprüft, ob in der Shell noch claude läuft (ein
/// gescheitertes `--resume` endet sofort und lässt die Shell am Prompt stehen).
pub const LANDED_CHECK_S: f64 = 8.0;

/// Was [`decide`] über die Umgebung wissen muss.
pub struct Context<'a> {
    pub session: SessionKey,
    /// Umgebungen, in denen das Deck Agenten starten kann.
    pub envs: &'a [Env],
    pub block_open: &'a dyn Fn(&str) -> bool,
    pub alive: &'a dyn Fn(&Shell) -> bool,
}

/// Warum ein Chat nicht zurückkommt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Skip {
    /// Sein Fenster lebt noch (nur das Deck startete neu).
    Alive,
    /// Gestorben in dieser Sitzung, während das Deck nicht lief.
    SameSession,
    /// Kurz vor dem Sitzungsende selbst geschlossen.
    ClosedByUser,
    /// Lief in einer Umgebung (Windows bzw. WSL), die es hier jetzt nicht gibt.
    OtherEnv,
    /// Sein Block ist nicht mehr im Deck.
    NoBlock,
}

impl Skip {
    fn text(self) -> &'static str {
        match self {
            Skip::Alive => "Fenster lebt",
            Skip::SameSession => "in dieser Sitzung geschlossen",
            Skip::ClosedByUser => "selbst geschlossen",
            Skip::OtherEnv => "Umgebung fehlt",
            Skip::NoBlock => "Block nicht verbunden",
        }
    }
}

/// Ein Chat, der wieder aufgeht.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub chat: Chat,
    /// Er lief gerade: mit Anstoß fortsetzen.
    pub nudge: bool,
    /// Er lag in der Ablage: versteckt öffnen.
    pub hidden: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Decision {
    /// Neuer Systemstart oder neue Anmeldung seit dem letzten Abbild.
    pub new_session: bool,
    /// In Startreihenfolge: Block für Block nach Platz, Weggelegte zuletzt.
    pub plans: Vec<Plan>,
    pub skipped: Vec<(String, Skip)>,
}

/// Im Abbild steht der Status nur zusammengefasst: lief (auch: wartete auf eine Freigabe)
/// oder ruhte. Der genaue wechselt bei jedem Werkzeugaufruf, die Datei würde laufend neu
/// geschrieben.
pub const STATUS_WORKING: &str = "working";
pub const STATUS_IDLE: &str = "idle";

/// Lief er gerade (denkt, arbeitet, wartet auf eine Freigabe)? Liest auch den genauen
/// Status älterer Abbilder.
pub fn was_working(status: Option<&str>) -> bool {
    status.is_some_and(|s| s == STATUS_WORKING || WORKING.contains(&s) || s == "waiting")
}

/// Der Status einer Zustandsdatei, wie das Abbild ihn speichert.
pub fn status_summary(raw: Option<&str>) -> Option<String> {
    raw.map(|s| if was_working(Some(s)) { STATUS_WORKING } else { STATUS_IDLE }.to_string())
}

/// Die Entscheidung beim Start des Decks.
pub fn decide(snap: &Snapshot, cx: &Context) -> Decision {
    let new_session = cx.session.differs_from(&snap.session);
    let mut d = Decision { new_session, ..Decision::default() };
    for c in &snap.chats {
        match judge(c, snap, cx, new_session) {
            Ok(plan) => d.plans.push(plan),
            Err(why) => d.skipped.push((c.slot.clone(), why)),
        }
    }
    d.plans.sort_by(|a, b| (a.hidden, a.chat.block.as_str(), a.chat.pos).cmp(&(b.hidden, b.chat.block.as_str(), b.chat.pos)));
    d
}

fn judge(c: &Chat, snap: &Snapshot, cx: &Context, new_session: bool) -> Result<Plan, Skip> {
    if c.shell.as_ref().is_some_and(|s| (cx.alive)(s)) {
        return Err(Skip::Alive);
    }
    // Noch eingefroren in derselben Sitzung: Windows brach das Herunterfahren ab, nachdem es
    // Terminals und Deck schon geschlossen hatte. Diese Chats schloss nicht der Nutzer.
    let earlier = new_session || snap.frozen_at.is_some() || c.shell.as_ref().is_some_and(|s| cx.session.began_after(s.started()));
    if !earlier && !c.restoring {
        return Err(Skip::SameSession);
    }
    // Ohne gemeldetes Sitzungsende ist er noch da, weil das Deck in der Frist starb.
    if let (Some(closed), Some(end)) = (c.closed_at, snap.frozen_at)
        && end - closed > crate::restore::NEAR_END_S
    {
        return Err(Skip::ClosedByUser);
    }
    if !cx.envs.contains(&c.env) {
        return Err(Skip::OtherEnv);
    }
    if !(cx.block_open)(&c.block) {
        return Err(Skip::NoBlock);
    }
    let mut chat = c.clone();
    chat.closed_at = None;
    Ok(Plan { nudge: was_working(c.status.as_deref()), hidden: c.side.is_some(), chat })
}

/// Eine Zeile fürs Protokoll; `None`, wenn es nichts zu sagen gibt (alle Fenster leben).
pub fn log_line(d: &Decision) -> Option<String> {
    let skipped: Vec<String> = d.skipped.iter().filter(|(_, w)| *w != Skip::Alive).map(|(s, w)| format!("{s} ({})", w.text())).collect();
    if d.plans.is_empty() && skipped.is_empty() {
        return None;
    }
    let head = if d.new_session { "Neue Sitzung von Windows seit dem letzten Lauf" } else { "Keine neue Sitzung seit dem letzten Lauf" };
    let names: Vec<&str> = d.plans.iter().map(|p| p.chat.slot.as_str()).collect();
    let mut line = format!("{head}: {} Chats werden wiederhergestellt", names.len());
    if !names.is_empty() {
        line.push_str(&format!(" ({})", names.join(", ")));
    }
    if !skipped.is_empty() {
        line.push_str(&format!("; nicht: {}", skipped.join(", ")));
    }
    Some(line)
}

/// Erster Prompt eines wiederhergestellten Chats, der mitten in der Arbeit war. Ohne
/// Gedankenstriche und Anführungszeichen: er geht als Argument durch PowerShell.
pub fn restore_prompt(lang: Lang) -> &'static str {
    lang.l(
        "Der Rechner wurde neu gestartet, das Agent Deck hat die Session fortgesetzt. Prüf kurz, wo du stehengeblieben bist, und mach dann weiter.",
        "The computer was restarted, Agent Deck resumed the session. Check briefly where you left off, then carry on.",
    )
}

/// Was ein Schritt der [`Queue`] ergab.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// Die Shell lebt, unter diesem Slot-Namen.
    Confirmed(Plan, String),
    /// Unter seinem Namen lebte schon vor dem Start eine Shell: Windows Terminal (oder
    /// Windows selbst) hat das Fenster wiederhergestellt. Ein zweites ginge doppelt auf.
    Found(Plan),
    /// Auch der letzte Versuch kam nicht an.
    GaveUp(Plan, u32),
}

struct Item {
    plan: Plan,
    pending: Pending,
}

/// Die Chats, die noch aufgehen sollen, einer nach dem anderen.
#[derive(Default)]
pub struct Queue {
    items: Vec<Item>,
    next_at: f64,
}

impl Queue {
    pub fn new(plans: Vec<Plan>, now: f64) -> Queue {
        let items = plans
            .into_iter()
            .map(|plan| {
                let c = &plan.chat;
                let resume = crash_resume::Plan {
                    slot: c.slot.clone(),
                    session_id: c.session_id.clone(),
                    cwd: c.cwd.clone(),
                    model: c.model.clone(),
                    effort: c.effort.clone(),
                    mode: c.mode.clone(),
                    nudge: plan.nudge,
                    due: 0.0,
                };
                Item { pending: Pending::new(resume), plan }
            })
            .collect();
        Queue { items, next_at: now + START_DELAY_S }
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Slots, die frei gehalten werden (ihr Platz in der Ablage, ihr worktree, ihr Name).
    pub fn holds(&self) -> Vec<String> {
        self.items.iter().flat_map(|i| i.pending.holds()).collect()
    }

    /// Fertige melden und sagen, welcher jetzt starten darf (Index für [`Queue::plan`]
    /// und [`Queue::launched`]). Gestartet wird nur, wenn keiner mehr unterwegs ist.
    pub fn step(&mut self, now: f64, alive: impl Fn(&str) -> bool) -> (Vec<Event>, Option<usize>) {
        let mut events = Vec::new();
        let mut keep = Vec::new();
        for mut it in std::mem::take(&mut self.items) {
            if it.pending.tries == 0 && alive(&it.plan.chat.slot) {
                events.push(Event::Found(it.plan));
                continue;
            }
            match it.pending.step(now, &alive) {
                crash_resume::Step::Confirmed(name) => {
                    self.next_at = self.next_at.max(now + GAP_S);
                    events.push(Event::Confirmed(it.plan, name));
                }
                crash_resume::Step::GiveUp => events.push(Event::GaveUp(it.plan, it.pending.tries)),
                _ => keep.push(it),
            }
        }
        self.items = keep;
        let in_flight = self.items.iter().any(|i| i.pending.launched.is_some());
        let due = |i: &Item| i.pending.launched.is_none() && now >= i.pending.plan.due;
        let next = (!in_flight && now >= self.next_at).then(|| self.items.iter().position(due)).flatten();
        (events, next)
    }

    pub fn plan(&self, i: usize) -> &Plan {
        &self.items[i].plan
    }

    /// Nach dem Start von `i`: unter `name` gestartet (`None` = nicht angenommen).
    pub fn launched(&mut self, i: usize, name: Option<String>, now: f64) {
        self.items[i].pending.launched_as(name, now);
        self.next_at = now + GAP_S;
    }
}

#[cfg(test)]
#[path = "restore_plan_tests.rs"]
mod tests;
