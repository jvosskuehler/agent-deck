//! Agenten schließen, auch mehrere schnell hintereinander, unter einem Vorhang.
//!
//! [`WtHost::close_agent`] reiht jedes Schließen in die [`CloseQueue`] ein. Der erste
//! Auftrag zieht den Vorhang, versteckt jedes Fenster sofort und legt die übrigen des
//! Blocks zusammen. Wer klickt, solange der Vorhang steht oder bis 0,45 s nach dem letzten
//! Klick ([`after_round`]), kommt unter denselben. Die Shells beendet erst danach ein
//! eigener Thread ([`end_shells`]): `taskkill /T` braucht rund 750 ms, so lange
//! stand vorher das Standbild.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use deck_core::open_batch::{After, after_round};
use deck_win::Hwnd;
use deck_win::effects::Processes;

use super::open::ParkedNow;
use super::*;

/// Ein angefordertes Schließen.
pub(super) struct CloseRequest {
    pub slot: String,
    pub win: String,
    pub pid: u32,
    /// Die `.wtpid`-Datei des Slots, weg, sobald die Shell beendet ist.
    pub pid_file: PathBuf,
    /// Die übrigen des Blocks in ihrer Lage beim Klick.
    pub rest: Vec<String>,
}

/// Schließen, die der Arbeiter-Thread noch nicht übernommen hat.
pub(super) type CloseQueue = Arc<Mutex<VecDeque<CloseRequest>>>;

/// Ein Agent, dessen Fenster schon versteckt ist und dessen Shell noch lebt.
pub(super) struct Ending {
    request: CloseRequest,
    hidden: Option<Hwnd>,
}

fn take_all(queue: &CloseQueue) -> Vec<CloseRequest> {
    queue.lock().map(|mut q| q.drain(..).collect()).unwrap_or_default()
}

fn queued(queue: &CloseQueue) -> bool {
    queue.lock().map(|q| !q.is_empty()).unwrap_or(false)
}

fn hide(d: &dyn Desktop, request: CloseRequest) -> Ending {
    let window = wt_tiles::hwnd_of(d, &request.slot);
    if let Some(h) = window {
        crate::focus_heir::hand_over(d, h);
    }
    let hidden = window.filter(|h| match d.set_visible(*h, false) {
        Ok(_) => true,
        Err(e) => {
            note(format!("Agent {}: verstecken beim Schließen ging nicht ({e})", request.slot));
            false
        }
    });
    Ending { request, hidden }
}

/// Auf dem Arbeiter-Thread: alle wartenden Schließen übernehmen, Fenster verstecken und
/// die übrigen legen. Die Shells leben danach noch: beenden mit [`end_shells`].
pub(super) fn close_queued(d: &dyn Desktop, queue: &CloseQueue, hold: &FrameHold, parked: &ParkedNow) -> Vec<Ending> {
    let Some(first) = queue.lock().ok().and_then(|q| q.front().map(|r| r.slot.clone())) else { return Vec::new() };
    let around = wt_tiles::hwnd_of(d, &first).and_then(|h| d.window_rect(h));
    let mut ending: Vec<Ending> = Vec::new();
    let mut blocks: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut rounds = 0;
    let start = Instant::now();
    let last_click = std::cell::Cell::new(0.0);
    under_curtain_rounds(
        d,
        around,
        hold,
        |wait| {
            rounds += 1;
            for r in take_all(queue) {
                last_click.set(start.elapsed().as_secs_f64());
                blocks.entry(r.win.clone()).or_insert_with(|| r.rest.clone());
                ending.push(hide(d, r));
            }
            // Ohne Vorhang nur verstecken: nachgelegt wird beim nächsten Takt.
            let Some(wait) = wait else { return };
            let gone: BTreeSet<&str> = ending.iter().map(|e| e.request.slot.as_str()).collect();
            for (win, rest) in &blocks {
                // Wer seit dem Klick aufging (ein Öffnen lief noch), rückt mit zusammen.
                let rest: Vec<String> = open::tile_now(d, win, rest, parked).into_iter().filter(|s| !gone.contains(s.as_str())).collect();
                if !rest.is_empty() {
                    place_until_still(d, &rest, wait, 2);
                }
            }
        },
        |wait| loop {
            // Wie beim Öffnen: ein schnell folgender Klick kommt noch unter diesen Vorhang.
            let now = start.elapsed().as_secs_f64();
            match after_round(now, now - last_click.get(), usize::from(queued(queue))) {
                After::Again => return true,
                After::Lift => return false,
                After::Hold => wait(Duration::from_millis(20)),
            }
        },
    );
    if ending.len() > 1 {
        let slots: Vec<&str> = ending.iter().map(|e| e.request.slot.as_str()).collect();
        note(format!("Agenten {} unter einem Vorhang geschlossen ({rounds} Runden)", slots.join(", ")));
    }
    ending
}

/// Die Shells der versteckten Agenten beenden. Geht das nicht, lebt der Agent weiter und
/// sein Fenster kommt wieder; das Kacheln im Takt nimmt es dann wie ein neues auf.
pub(super) fn end_shells(d: &dyn Desktop, procs: &dyn Processes, ending: Vec<Ending>) {
    for Ending { request: r, hidden } in ending {
        match procs.kill_tree(r.pid) {
            Ok(()) => {
                let _ = fs::remove_file(&r.pid_file);
                // Ein Ende ohne das Deck protokolliert `crash_resume` samt Urteil.
                note(format!("Agent {} beendet (vom Deck geschlossen)", r.slot));
            }
            Err(e) => {
                note(format!("wt_host.close pid={}: {e}", r.pid));
                if let Some(h) = hidden {
                    let _ = d.set_visible(h, true);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{FakeDesktop, FakeProcesses};
    use std::sync::RwLock;

    /// Wie im Host: erst unter dem Vorhang verstecken und legen, dann die Shells beenden.
    fn close_all(desk: &FakeDesktop, procs: &FakeProcesses, queue: &CloseQueue, parked: &ParkedNow) -> usize {
        let ending = close_queued(desk, queue, &FrameHold::default(), parked);
        let curtains = desk.curtains();
        end_shells(desk, procs, ending);
        curtains
    }

    fn request(slot: &str, pid: u32, rest: &[&str]) -> CloseRequest {
        CloseRequest {
            slot: slot.into(),
            win: "A".into(),
            pid,
            pid_file: PathBuf::from(format!("nirgends-{slot}.wtpid")),
            rest: rest.iter().map(|s| s.to_string()).collect(),
        }
    }

    fn three_columns() -> Arc<FakeDesktop> {
        let desk = Arc::new(FakeDesktop::default());
        desk.use_curtain();
        desk.add_wt(Hwnd(11), "A1", Rect::new(2, 2, 638, 1038), false);
        desk.add_wt(Hwnd(12), "A2", Rect::new(642, 2, 1278, 1038), false);
        desk.add_wt(Hwnd(13), "A3", Rect::new(1282, 2, 1918, 1038), false);
        desk
    }

    #[test]
    fn closing_hides_the_window_at_once_and_closes_the_gap_without_waiting_for_windows_terminal() {
        // Windows Terminal nimmt das Fenster hier nie weg (Attrappe): trotzdem rücken die
        // übrigen zusammen, und das Fenster des Geschlossenen liegt nirgends mehr.
        let desk = three_columns();
        let procs = FakeProcesses::default();
        let queue = CloseQueue::default();
        queue.lock().unwrap().push_back(request("A2", 42, &["A1", "A3"]));
        close_all(&desk, &procs, &queue, &ParkedNow::default());
        assert_eq!(*procs.killed.lock().unwrap(), [42]);
        assert_eq!(desk.visibility(), [(Hwnd(12), false)]);
        assert_eq!(desk.curtains(), 1);
        let placed = desk.placed();
        assert!(placed.contains(&(Hwnd(11), Rect::new(2, 2, 958, 1038))));
        assert!(placed.contains(&(Hwnd(13), Rect::new(962, 2, 1918, 1038))));
        assert!(placed.iter().all(|(h, _)| *h != Hwnd(12)));
    }

    #[test]
    fn quick_closes_share_one_curtain_and_the_rest_is_laid_once() {
        let desk = three_columns();
        let procs = FakeProcesses::default();
        let queue = CloseQueue::default();
        queue.lock().unwrap().push_back(request("A1", 41, &["A2", "A3"]));
        queue.lock().unwrap().push_back(request("A2", 42, &["A1", "A3"]));
        close_all(&desk, &procs, &queue, &ParkedNow::default());
        assert_eq!(desk.curtains(), 1, "ein Vorhang für beide");
        assert_eq!(*procs.killed.lock().unwrap(), [41, 42]);
        let placed = desk.placed();
        assert!(!placed.is_empty());
        assert!(placed.iter().all(|p| *p == (Hwnd(13), Rect::new(2, 2, 1918, 1038))), "keine Zwischenlage in zwei Spalten: {placed:?}");
        assert!(queue.lock().unwrap().is_empty());
    }

    #[test]
    fn the_curtain_is_lifted_before_the_slow_shell_end() {
        let desk = three_columns();
        let queue = CloseQueue::default();
        queue.lock().unwrap().push_back(request("A2", 42, &["A1", "A3"]));
        let ending = close_queued(desk.as_ref(), &queue, &FrameHold::default(), &ParkedNow::default());
        assert_eq!(desk.curtains(), 1);
        assert_eq!(desk.visibility(), [(Hwnd(12), false)], "schon versteckt");
        assert_eq!(ending.len(), 1, "die Shell beendet erst end_shells");
    }

    #[test]
    fn a_shell_that_cannot_be_ended_gets_its_window_back() {
        let desk = three_columns();
        let procs = FakeProcesses::default();
        procs.refuse_kill.store(true, std::sync::atomic::Ordering::SeqCst);
        let queue = CloseQueue::default();
        queue.lock().unwrap().push_back(request("A2", 42, &["A1", "A3"]));
        close_all(&desk, &procs, &queue, &ParkedNow::default());
        assert_eq!(desk.visibility(), [(Hwnd(12), false), (Hwnd(12), true)], "wieder zu sehen");
    }

    #[test]
    fn a_parked_window_seen_while_closing_is_not_tiled() {
        let desk = three_columns();
        let procs = FakeProcesses::default();
        let queue = CloseQueue::default();
        queue.lock().unwrap().push_back(request("A1", 41, &["A2"]));
        let parked: ParkedNow = Arc::new(RwLock::new(vec!["A3".into()]));
        close_all(&desk, &procs, &queue, &parked);
        assert!(desk.placed().iter().all(|(h, _)| *h != Hwnd(13)), "die Ablage wird nie gekachelt");
    }
}
