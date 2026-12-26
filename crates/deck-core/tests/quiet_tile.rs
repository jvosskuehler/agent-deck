//! Was eine ruhende Kachel zeigt, während im Hintergrund noch etwas läuft.

use deck_core::quiet_tile::{count_subagents, subagents, workers};
use deck_core::worker::record::{Owner, Phase, WorkerRecord};
use serde_json::json;

fn worker(session: &str, shell: &str, phase: Phase) -> WorkerRecord {
    let some = |s: &str| (!s.is_empty()).then(|| s.to_string());
    WorkerRecord { owner: Owner { session: some(session), shell: some(shell) }, phase, ..Default::default() }
}

#[test]
fn only_running_subagents_count_a_dev_server_in_the_background_does_not() {
    let tasks = json!([
        {"id": "a", "type": "subagent", "status": "running"},
        {"id": "b", "type": "subagent", "status": "completed"},
        {"id": "c", "type": "shell", "status": "running", "command": "npm run dev"}
    ]);
    assert_eq!(count_subagents(&tasks), 1);
    assert_eq!(count_subagents(&json!(null)), 0);
}

#[test]
fn an_old_subagent_count_is_not_believed_forever() {
    let st = json!({"ts": 100.0, "subagents": 2}).as_object().unwrap().clone();
    assert_eq!(subagents(Some(&st), 200.0), 2);
    assert_eq!(subagents(Some(&st), 100.0 + 3601.0), 0);
    assert_eq!(subagents(None, 200.0), 0);
}

#[test]
fn a_worker_belongs_to_a_chat_by_session_or_by_window_and_never_by_an_empty_mark() {
    let all = [worker("s1", "", Phase::Running), worker("alt", "7.1", Phase::Queued), worker("", "", Phase::Running), worker("s2", "9.1", Phase::Running)];
    assert_eq!(workers(all.iter().map(|w| (&w.owner, w.phase)), "s1", "7.1"), (1, 1));
    assert_eq!(workers(all.iter().map(|w| (&w.owner, w.phase)), "", ""), (0, 0));
}
