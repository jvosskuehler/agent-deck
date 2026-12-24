//! Neue Agentenfenster öffnen, auch mehrere schnell hintereinander, unter einem Vorhang
//! (`deck_core::open_batch`).
//!
//! [`WtHost::create_agent`] reiht jeden Start in die [`OpenQueue`] ein und gibt dem
//! Arbeiter-Thread einen Auftrag. Der erste Auftrag zieht den Vorhang, startet alles, was
//! in der Schlange steht oder dazukommt, solange er steht, und legt am Ende jeden
//! betroffenen Block einmal: wer schon lag, in seiner Lage von vorher, die Neuen in
//! Klickreihenfolge dahinter. Die übrigen Aufträge finden die Schlange dann leer.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex, RwLock};

use deck_core::open_batch::{After, Next, OpenBatch, after_round};

use super::*;

/// Ein angeforderter Start, noch nicht gestartet.
pub(super) struct OpenRequest {
    pub win: String,
    pub name: String,
    /// Kommandozeile für `wt.exe`.
    pub line: Vec<String>,
    /// Die Kachel, in der das Fenster aufgeht (für den Monitor des Vorhangs).
    pub target: Option<Rect>,
    /// Ohne Vorhang: die liegenden beim Klick und wie viele vor diesem angefordert waren.
    pub order: Vec<String>,
    pub ahead: usize,
    /// Das versteckte Fenster der Reserve zeigen statt `line` zu starten (`wt_reserve.rs`).
    pub reserve: bool,
}

/// Starts, die der Arbeiter-Thread noch nicht übernommen hat.
pub(super) type OpenQueue = Arc<Mutex<VecDeque<OpenRequest>>>;

/// Weggelegte Slots (Standby-Ablage), für Aufträge auf dem Arbeiter-Thread.
pub(super) type ParkedNow = Arc<RwLock<Vec<String>>>;

fn take_all(queue: &OpenQueue) -> Vec<OpenRequest> {
    queue.lock().map(|mut q| q.drain(..).collect()).unwrap_or_default()
}

fn queued(queue: &OpenQueue) -> usize {
    queue.lock().map(|q| q.len()).unwrap_or(0)
}

fn secs(since: Instant) -> f64 {
    since.elapsed().as_secs_f64()
}

/// Die Slots des Blocks `win`, deren Fenster jetzt offen auf dem Bildschirm stehen.
pub(super) fn on_screen(d: &dyn Desktop, win: &str) -> Vec<String> {
    let all: Vec<String> = d.class_windows(wt::WINDOW_CLASS).into_iter().filter(|w| !w.minimized).filter_map(|w| wt::slot_from_title(Some(&w.title))).collect();
    wt::slots_of(win, &all)
}

/// Wen ein Auftrag jetzt kachelt ([`deck_core::arrange::tile_set`]): die beim Einreihen
/// bekannten und alles, was inzwischen im Block offen steht, ohne die weggelegten.
pub(super) fn tile_now(d: &dyn Desktop, win: &str, known: &[String], parked: &ParkedNow) -> Vec<String> {
    let parked = parked.read().map(|p| p.clone()).unwrap_or_default();
    deck_core::arrange::tile_set(known, &on_screen(d, win), &parked)
}

/// Einen Start ausführen: `wt.exe` aufrufen oder die Reserve in ihre Kachel holen.
fn begin(d: &dyn Desktop, launcher: &dyn crate::wt_setup::Launcher, r: &OpenRequest) {
    if !r.reserve {
        launcher.launch(&r.line);
        return;
    }
    let Some(h) = d.find_window(wt::WINDOW_CLASS, &r.name) else {
        note(format!("Reserve-Agent {}: Fenster beim Übernehmen weg", r.name));
        return;
    };
    if let Some(t) = r.target {
        let _ = d.place(h, t);
    }
    if let Err(e) = d.set_visible(h, true) {
        note(format!("Reserve-Agent {}: zeigen ging nicht ({e})", r.name));
    }
    if let Err(e) = d.focus(h) {
        note(format!("Reserve-Agent {}: Fokus ging nicht ({e})", r.name));
    }
}

/// Gestartete, deren Fenster inzwischen da ist, als aufgegangen vermerken.
fn mark_appeared(d: &dyn Desktop, batch: &mut OpenBatch) {
    for s in batch.missing() {
        if wt_tiles::hwnd_of(d, &s).is_some() {
            batch.appeared(&s);
        }
    }
}

/// Auf dem Arbeiter-Thread: alle wartenden Starts übernehmen ([`OpenBatch`]). Kommt ein
/// Klick, während schon gelegt wird, übernimmt ihn derselbe Vorhang in einer weiteren Runde.
pub(super) fn open_queued(d: &dyn Desktop, launcher: &dyn crate::wt_setup::Launcher, queue: &OpenQueue, hold: &FrameHold, parked: &ParkedNow) {
    let Some(around) = queue.lock().ok().and_then(|q| q.front().map(|r| r.target)) else { return };
    let start = Instant::now();
    let mut batch = OpenBatch::new(0.0);
    // Je Block: wer beim ersten Start schon lag (in seiner Lage), dann die Neuen.
    let mut blocks: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut last: Option<String> = None;
    let mut rounds = 0;
    let last_click = std::cell::Cell::new(0.0);
    let more = |wait: &dyn Fn(Duration)| loop {
        let now = secs(start);
        match after_round(now, now - last_click.get(), queued(queue)) {
            After::Again => return true,
            After::Lift => return false,
            After::Hold => wait(Duration::from_millis(20)),
        }
    };
    under_curtain_rounds(
        d,
        around,
        hold,
        |wait| {
            let Some(wait) = wait else {
                // Ohne Vorhang einer nach dem anderen: erst die liegenden beiseite, dann das
                // neue in die frei gewordene Kachel.
                for r in take_all(queue) {
                    if !r.order.is_empty() {
                        wt_tiles::tile(d, &r.order, r.ahead + 1);
                    }
                    begin(d, launcher, &r);
                }
                return;
            };
            rounds += 1;
            loop {
                match batch.next(secs(start), queued(queue)) {
                    Next::Launch => {
                        for r in take_all(queue) {
                            let order = blocks.entry(r.win.clone()).or_insert_with(|| {
                                let set = tile_now(d, &r.win, &[], parked);
                                wt_tiles::screen_rows(d, &set).concat()
                            });
                            order.push(r.name.clone());
                            begin(d, launcher, &r);
                            batch.launched(&r.name, secs(start));
                            last_click.set(secs(start));
                            last = Some(r.name);
                        }
                        // Die liegenden rücken schon beiseite und zeichnen neu, während Windows
                        // Terminal die neuen Fenster aufbaut: am Ende hält der Vorhang kürzer.
                        mark_appeared(d, &mut batch);
                        let missing = batch.missing();
                        for order in blocks.values() {
                            wt_tiles::tile(d, order, order.iter().filter(|s| missing.contains(s)).count());
                        }
                    }
                    Next::Wait => {
                        wait(Duration::from_millis(40));
                        mark_appeared(d, &mut batch);
                    }
                    Next::Place => break,
                }
            }
            // Windows Terminal setzt die Größe eines frischen Fensters gern noch einmal selbst
            // (ganze Zeichen, Rand weg): so lange nachlegen, bis es hält.
            for order in blocks.values() {
                place_until_still(d, order, wait, OPEN_ROUNDS);
            }
            // Jedes neue Fenster holte sich beim Aufgehen die Tastatur; der zuletzt angeklickte
            // soll sie haben, und zwar bevor der Vorhang weg ist.
            if let Some(h) = batch.last_up().or(last.as_deref()).and_then(|s| wt_tiles::hwnd_of(d, s))
                && d.foreground().map(|w| w.hwnd) != Some(h)
            {
                let _ = d.focus(h);
            }
        },
        more,
    );
    let missing = batch.missing();
    if !missing.is_empty() {
        note(format!("Neue Agenten ohne Fenster nach {:.1} s: {}", secs(start), missing.join(", ")));
    }
    let all = batch.slots();
    if all.len() > 1 {
        note(format!("Neue Agenten {} unter einem Vorhang geöffnet ({:.1} s, {rounds} Runden)", all.join(", "), secs(start)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::FakeDesktop;
    use deck_win::Hwnd;
    use std::sync::atomic::{AtomicIsize, Ordering};

    /// Starter, dessen Fenster sofort aufgeht, klein in der Ecke (Titel = Slot).
    struct Opening {
        desk: Arc<FakeDesktop>,
        next: AtomicIsize,
        started: Mutex<Vec<String>>,
    }

    impl crate::wt_setup::Launcher for Opening {
        fn launch(&self, argv: &[String]) -> bool {
            let slot = argv[0].clone();
            let h = self.next.fetch_add(1, Ordering::SeqCst);
            self.desk.add_wt(Hwnd(h), &slot, Rect::new(10, 10, 410, 310), false);
            self.started.lock().unwrap().push(slot);
            true
        }
    }

    fn request(name: &str) -> OpenRequest {
        OpenRequest { win: "A".into(), name: name.into(), line: vec![name.into()], target: Some(Rect::new(0, 0, 100, 100)), order: Vec::new(), ahead: 0, reserve: false }
    }

    #[test]
    fn quick_clicks_open_under_one_curtain_and_the_block_is_laid_once_in_click_order() {
        let desk = Arc::new(FakeDesktop::default());
        desk.use_curtain();
        desk.add_wt(Hwnd(11), "A1", Rect::new(2, 2, 1918, 1038), false);
        let launcher = Opening { desk: desk.clone(), next: AtomicIsize::new(12), started: Mutex::default() };
        let queue = OpenQueue::default();
        for n in ["A2", "A3", "A4"] {
            queue.lock().unwrap().push_back(request(n));
        }
        open_queued(desk.as_ref(), &launcher, &queue, &FrameHold::default(), &ParkedNow::default());
        assert_eq!(desk.curtains(), 1, "ein Vorhang für alle drei");
        assert_eq!(*launcher.started.lock().unwrap(), ["A2", "A3", "A4"]);
        assert!(queue.lock().unwrap().is_empty());
        // 2 × 2 auf 1920 × 1040, jedes Fenster nur an seine endgültige Kachel.
        let want = [
            (Hwnd(11), Rect::new(2, 2, 958, 518)),
            (Hwnd(12), Rect::new(962, 2, 1918, 518)),
            (Hwnd(13), Rect::new(2, 522, 958, 1038)),
            (Hwnd(14), Rect::new(962, 522, 1918, 1038)),
        ];
        for (h, r) in desk.placed() {
            assert_eq!(Some(&(h, r)), want.iter().find(|(w, _)| *w == h), "keine Zwischenlage");
        }
        assert_eq!(desk.focused().last(), Some(&Hwnd(14)), "der zuletzt angeklickte hat die Tastatur");
    }

    #[test]
    fn a_reserve_taken_over_among_quick_clicks_comes_under_the_same_curtain() {
        let desk = Arc::new(FakeDesktop::default());
        desk.use_curtain();
        desk.add_wt(Hwnd(11), "A1", Rect::new(2, 2, 1918, 1038), false);
        desk.add_wt(Hwnd(30), "A2", Rect::new(500, 500, 900, 800), false);
        desk.set_visible(Hwnd(30), false).unwrap();
        let launcher = Opening { desk: desk.clone(), next: AtomicIsize::new(12), started: Mutex::default() };
        let queue = OpenQueue::default();
        queue.lock().unwrap().push_back(OpenRequest { reserve: true, line: Vec::new(), ..request("A2") });
        queue.lock().unwrap().push_back(request("A3"));
        open_queued(desk.as_ref(), &launcher, &queue, &FrameHold::default(), &ParkedNow::default());
        assert_eq!(desk.curtains(), 1);
        assert_eq!(*launcher.started.lock().unwrap(), ["A3"], "die Reserve startet kein wt.exe");
        assert_eq!(desk.visibility().last(), Some(&(Hwnd(30), true)));
        let a2: Vec<Rect> = desk.placed().into_iter().filter(|(h, _)| *h == Hwnd(30)).map(|(_, r)| r).collect();
        assert_eq!(a2.last(), Some(&Rect::new(642, 2, 1278, 1038)), "mittlere Spalte, in Klickreihenfolge");
    }

    #[test]
    fn a_parked_window_is_left_out_of_the_block_a_new_agent_joins() {
        let desk = Arc::new(FakeDesktop::default());
        desk.use_curtain();
        desk.add_wt(Hwnd(11), "A1", Rect::new(2, 2, 958, 1038), false);
        // A2 liegt in der Ablage, ist aber gerade zu sehen (Vorschau).
        desk.add_wt(Hwnd(12), "A2", Rect::new(962, 2, 1918, 1038), false);
        let launcher = Opening { desk: desk.clone(), next: AtomicIsize::new(13), started: Mutex::default() };
        let queue = OpenQueue::default();
        queue.lock().unwrap().push_back(request("A3"));
        let parked: ParkedNow = Arc::new(RwLock::new(vec!["A2".into()]));
        open_queued(desk.as_ref(), &launcher, &queue, &FrameHold::default(), &parked);
        assert!(desk.placed().iter().all(|(h, _)| *h != Hwnd(12)), "die Ablage wird nie gekachelt");
        assert!(desk.placed().contains(&(Hwnd(13), Rect::new(962, 2, 1918, 1038))));
    }

    #[test]
    fn a_click_while_the_block_is_being_laid_gets_another_round_under_the_same_curtain() {
        let desk = FakeDesktop::default();
        desk.use_curtain();
        let rounds = std::cell::Cell::new(0);
        under_curtain_rounds(&desk, Some(Rect::new(0, 0, 100, 100)), &FrameHold::default(), |_| rounds.set(rounds.get() + 1), |_| rounds.get() < 2);
        assert_eq!(rounds.get(), 2);
        assert_eq!(desk.curtains(), 1, "kein kurzes Lüften zwischen den Runden");
    }
}
