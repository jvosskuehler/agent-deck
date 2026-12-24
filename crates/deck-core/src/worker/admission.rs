//! Wer als Nächstes laufen darf. Es gibt keinen Verteiler: jeder Aufseher fragt selbst,
//! alle unter derselben Sperre und mit denselben Zustandsdateien.
//!
//! Einen Platz belegt nur, wer läuft oder startet. Wer auf ein Konto wartet (`waiting`),
//! gibt ihn frei und stellt sich nicht vor andere.

use std::collections::HashMap;

use super::limits::Limits;
use super::record::{Phase, WorkerRecord};
use super::rules::leaves;
use crate::account_choice::{Choice, target_with_models};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Gate {
    Go,
    /// Alle Plätze sind belegt.
    Full,
    /// Ein anderer ist vorher dran.
    Behind(String),
    /// Dieser Vorgänger ist noch nicht `done`.
    After(String),
}

fn seated(r: &WorkerRecord) -> bool {
    matches!(r.phase, Phase::Starting | Phase::Running)
}

fn open_dependency<'a>(r: &'a WorkerRecord, all: &[WorkerRecord]) -> Option<&'a str> {
    r.after.iter().map(String::as_str).find(|n| !all.iter().any(|o| o.name == *n && o.phase == Phase::Done))
}

/// Angefangene Arbeit zuerst, dann Vorrang, dann wer länger wartet.
fn before(a: &WorkerRecord, b: &WorkerRecord) -> bool {
    let key = |r: &WorkerRecord| (r.session_id.is_none(), -r.priority);
    key(a).cmp(&key(b)).then(a.started_at.total_cmp(&b.started_at)).then(a.name.cmp(&b.name)).is_lt()
}

/// Darf `me` jetzt starten? `all`: beendete Arbeiter und die mit lebendem Aufseher; ein
/// verwaister hielte sonst alle auf.
pub fn gate(me: &WorkerRecord, all: &[WorkerRecord], limits: &Limits) -> Gate {
    if let Some(name) = open_dependency(me, all) {
        return Gate::After(name.into());
    }
    let others = || all.iter().filter(|r| r.name != me.name);
    if others().filter(|r| seated(r)).count() >= limits.max_workers.max(1) {
        return Gate::Full;
    }
    let first = others().find(|r| r.phase == Phase::Queued && open_dependency(r, all).is_none() && before(r, me));
    first.map_or(Gate::Go, |r| Gate::Behind(r.name.clone()))
}

/// Wie viele Arbeiter je Konto laufen, ohne `me`.
pub fn loads(me: &str, all: &[WorkerRecord]) -> HashMap<String, usize> {
    let mut out = HashMap::new();
    for r in all.iter().filter(|r| r.name != me && seated(r) && !r.account.is_empty()) {
        *out.entry(r.account.clone()).or_default() += 1;
    }
    out
}

/// Das Konto für einen Arbeiter: wie bei Chats, aber zuerst unter Konten mit weniger als
/// `per_account` Arbeitern. Sind alle so belegt, das mit den wenigsten.
pub fn account<'a>(choices: &[Choice<'a>], from: Option<&str>, loads: &HashMap<String, usize>, limits: &Limits, model_room: impl Fn(&str) -> bool) -> Option<&'a str> {
    let load = |id: &str| loads.get(id).copied().unwrap_or(0);
    let mut cap = limits.per_account.max(1);
    let top = choices.iter().map(|c| load(c.id)).max().unwrap_or(0);
    loop {
        let free: Vec<Choice<'a>> = choices.iter().filter(|c| load(c.id) < cap).cloned().collect();
        let found = target_with_models(&free, from, &model_room, false);
        if found.is_some() || cap > top {
            return found;
        }
        cap += 1;
    }
}

/// Wohin ein Arbeiter von `current` aus von selbst wechselt; `None` = bleiben.
pub fn switch_to<'a>(
    current: &str,
    choices: &[Choice<'a>],
    last_switch: Option<f64>,
    now: f64,
    loads: &HashMap<String, usize>,
    limits: &Limits,
    model_room: impl Fn(&str) -> bool,
) -> Option<&'a str> {
    leaves(current, choices, last_switch, now).then(|| account(choices, Some(current), loads, limits, model_room)).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::account_choice::Standing;

    fn rec(name: &str, phase: Phase, started_at: f64) -> WorkerRecord {
        WorkerRecord { name: name.into(), phase, started_at, ..WorkerRecord::default() }
    }

    fn max(n: usize) -> Limits {
        Limits { max_workers: n, ..Limits::default() }
    }

    #[test]
    fn a_seat_is_taken_by_running_workers_but_not_by_those_waiting_for_an_account() {
        let me = rec("me", Phase::Queued, 9.0);
        let all = [rec("a", Phase::Running, 1.0), rec("b", Phase::Waiting, 2.0), rec("c", Phase::Done, 3.0), me.clone()];
        assert_eq!(gate(&me, &all, &max(2)), Gate::Go);
        assert_eq!(gate(&me, &all, &max(1)), Gate::Full);
    }

    #[test]
    fn started_work_goes_first_then_priority_then_the_longer_wait() {
        let old = rec("alt", Phase::Queued, 1.0);
        let urgent = WorkerRecord { priority: 5, ..rec("eilig", Phase::Queued, 2.0) };
        let begun = WorkerRecord { session_id: Some("s".into()), ..rec("angefangen", Phase::Queued, 3.0) };
        let all = [old.clone(), urgent.clone(), begun.clone()];
        assert_eq!(gate(&begun, &all, &max(8)), Gate::Go);
        assert_eq!(gate(&urgent, &all, &max(8)), Gate::Behind("angefangen".into()));
        assert_eq!(gate(&old, &all[..2], &max(8)), Gate::Behind("eilig".into()));
    }

    #[test]
    fn a_worker_waits_for_its_predecessors_and_does_not_hold_up_others_meanwhile() {
        let second = WorkerRecord { after: vec!["erst".into()], priority: 9, ..rec("zweit", Phase::Queued, 1.0) };
        let other = rec("frei", Phase::Queued, 2.0);
        let all = |p| [rec("erst", p, 0.0), second.clone(), other.clone()];
        for p in [Phase::Running, Phase::Failed, Phase::Stopped] {
            assert_eq!(gate(&second, &all(p), &max(8)), Gate::After("erst".into()), "{p:?}");
            assert_eq!(gate(&other, &all(p), &max(8)), Gate::Go);
        }
        assert_eq!(gate(&second, &all(Phase::Done), &max(8)), Gate::Go);
    }

    #[test]
    fn workers_spread_over_the_accounts_instead_of_emptying_one_together() {
        let choice = |id, week_end| Choice { id, signed_in: true, standing: Standing { session: Some(10), week: Some(10), week_resets_at: Some(week_end) } };
        let choices = [choice("frueh", 100), choice("spaet", 200)];
        let l = Limits { per_account: 2, ..Limits::default() };
        let mut all: Vec<WorkerRecord> = Vec::new();
        for i in 0..6 {
            let id = account(&choices, None, &loads("neu", &all), &l, |_| true).unwrap();
            all.push(WorkerRecord { account: id.into(), ..rec(&format!("w{i}"), Phase::Running, i as f64) });
        }
        let used: Vec<&str> = all.iter().map(|r| r.account.as_str()).collect();
        assert_eq!(used, ["frueh", "frueh", "spaet", "spaet", "frueh", "spaet"]);
    }

    #[test]
    fn an_account_without_room_is_never_chosen_however_empty_of_workers() {
        let full = Choice { id: "voll", signed_in: true, standing: Standing { session: Some(99), week: Some(10), week_resets_at: None } };
        assert_eq!(account(&[full], None, &HashMap::new(), &Limits::default(), |_| true), None);
    }
}
