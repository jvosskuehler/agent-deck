use super::*;
use crate::testing::FakeDesktop;
use std::collections::BTreeMap;
use std::sync::RwLock;

fn hosts() -> HostMap {
    Arc::new(RwLock::new(BTreeMap::from([("A".to_string(), "C:/r".to_string())])))
}

fn watch(d: &Arc<FakeDesktop>) -> ShadowWatch {
    ShadowWatch::new(d.clone(), hosts(), StatusMap::default())
}

/// Raster 2 × 2 wie gekachelt (Ring 2 px), das vierte Feld fehlt.
fn grid(d: &Arc<FakeDesktop>) -> ShadowWatch {
    d.add_wt(Hwnd(11), "A1", Rect::new(2, 2, 798, 598), false);
    d.add_wt(Hwnd(12), "A2", Rect::new(802, 2, 1598, 598), false);
    d.add_wt(Hwnd(13), "A3", Rect::new(2, 602, 798, 1198), false);
    watch(d)
}

fn seam(right: bool, bottom: bool) -> RingPaint {
    RingPaint::Seam { paper: 0xFAF4ED, line: 0xCECACD, line_px: 1, right, bottom }
}

fn paints(w: &ShadowWatch) -> Vec<RingPaint> {
    w.rings.iter().map(|r| r.paint).collect()
}

#[test]
fn each_line_belongs_to_the_window_left_of_or_above_it_and_the_status_does_not_color_it() {
    let d = Arc::new(FakeDesktop::default());
    let mut w = grid(&d);
    w.statuses.write().unwrap().insert("A1".into(), Status::Waiting);
    w.step();
    assert_eq!(paints(&w), [seam(true, true), seam(false, false), seam(false, false)]);
}

#[test]
fn the_line_also_runs_along_a_filled_gap_and_goes_all_around_a_lone_window() {
    let d = Arc::new(FakeDesktop::default());
    let mut w = grid(&d);
    d.add_wt(Hwnd(14), "A4", Rect::new(3000, 0, 3800, 600), false);
    *w.filled.lock().unwrap() = Some(Rect::new(800, 600, 1600, 1200));
    w.step();
    assert_eq!(paints(&w), [seam(true, true), seam(false, true), seam(true, false), RingPaint::Solid(0xCECACD)]);
}

#[test]
fn every_agent_with_a_status_glows_in_its_color_and_follows_it() {
    let d = Arc::new(FakeDesktop::default());
    let mut w = grid(&d);
    w.statuses.write().unwrap().insert("A2".into(), Status::Waiting);
    w.statuses.write().unwrap().insert("A3".into(), Status::Idle);
    w.step();
    let glow = |hwnd, rect, s, light| Glow { hwnd, rect, rgb: ring_rgb(s, light), strength: strength(s), blur: 28, scale: 1.0 };
    let (a2, a3) = ((800, 0, 1600, 600), (0, 600, 800, 1200));
    assert_eq!(w.glows, [glow(Hwnd(12), a2, Status::Waiting, true), glow(Hwnd(13), a3, Status::Idle, true)], "ohne Zustand keiner");
    w.statuses.write().unwrap().insert("A2".into(), Status::Done);
    assert!(w.step(), "ein neuer Zustand ist ein neuer Plan");
    assert_eq!(w.glows[0], glow(Hwnd(12), a2, Status::Done, true));
    d.set_light(Some(false));
    assert!(w.step());
    assert_eq!(w.glows[0], glow(Hwnd(12), a2, Status::Done, false), "dunkel die hellen Pigmente");
}

#[test]
fn flush_agents_lose_their_own_shadow_and_share_one_behind_the_lowest() {
    let d = Arc::new(FakeDesktop::default());
    d.add_wt(Hwnd(11), "A1", Rect::new(0, 0, 799, 600), false);
    d.add_wt(Hwnd(12), "A2", Rect::new(800, 0, 1600, 600), false);
    d.add_wt(Hwnd(13), "A3", Rect::new(3000, 0, 3800, 600), false);
    d.add_wt(Hwnd(14), "PowerShell", Rect::new(1601, 0, 2400, 600), false);
    // A2 liegt unter A1.
    d.raise(Hwnd(12)).unwrap();
    d.raise(Hwnd(11)).unwrap();
    let mut w = watch(&d);
    assert!(w.step());
    assert_eq!(d.shadows(), [(Hwnd(11), false), (Hwnd(12), false), (Hwnd(13), true)], "fremde Fenster bleiben unberührt");
    assert_eq!(w.plans.len(), 1);
    assert_eq!(w.rings.iter().map(|r| r.hwnd).collect::<Vec<_>>(), [Hwnd(11), Hwnd(12), Hwnd(13)], "auch das frei liegende A3");
    assert_eq!(w.plans[0].rects, [(0, 0, 799, 600), (800, 0, 1600, 600)]);
    assert_eq!(w.plans[0].below, Hwnd(12));
    assert!(!w.step(), "nichts bewegt: nichts neu");
    assert_eq!(d.shadows().len(), 3, "und nichts noch einmal gesetzt");
}

#[test]
fn a_window_dragged_out_of_the_block_gets_its_own_shadow_back() {
    let d = Arc::new(FakeDesktop::default());
    d.add_wt(Hwnd(11), "A1", Rect::new(0, 0, 800, 600), false);
    d.add_wt(Hwnd(12), "A2", Rect::new(800, 0, 1600, 600), false);
    let mut w = watch(&d);
    w.step();
    d.move_wt(Hwnd(12), Rect::new(900, 300, 1700, 900));
    assert!(w.step());
    assert!(w.plans.is_empty());
    assert_eq!(d.shadows()[2..], [(Hwnd(11), true), (Hwnd(12), true)]);
}

#[test]
fn bringing_another_agent_to_the_front_only_restacks_the_shadow() {
    let d = Arc::new(FakeDesktop::default());
    d.add_wt(Hwnd(11), "A1", Rect::new(0, 0, 799, 600), false);
    d.add_wt(Hwnd(12), "A2", Rect::new(800, 0, 1600, 600), false);
    let mut w = watch(&d);
    w.step();
    let before = w.plans[0].clone();
    // Windows zählt die Fenster von vorn nach hinten auf: A1 vorn heißt A1 zuerst.
    d.remove_wt(Hwnd(12));
    d.add_wt(Hwnd(12), "A2", Rect::new(800, 0, 1600, 600), false);
    w.step();
    let after = &w.plans[0];
    assert_eq!(&after.rects, &before.rects, "dieselbe Gruppe, nur anders gestapelt");
}

#[test]
fn a_shadow_whose_group_keeps_its_area_is_painted_over_not_hidden() {
    let d = Arc::new(FakeDesktop::default());
    d.add_wt(Hwnd(11), "A1", Rect::new(0, 0, 799, 600), false);
    d.add_wt(Hwnd(12), "A2", Rect::new(800, 0, 1600, 600), false);
    let mut w = watch(&d);
    w.step();
    let before = w.plans[0].clone();
    d.move_wt(Hwnd(11), Rect::new(801, 0, 1600, 600));
    d.move_wt(Hwnd(12), Rect::new(0, 0, 800, 600));
    w.step();
    assert!(!before.stale_in(&w.plans[0]), "Plätze getauscht: dieselbe Fläche");
    d.move_wt(Hwnd(12), Rect::new(0, 300, 800, 900));
    w.step();
    assert!(before.stale_in(&w.plans[0]), "Gruppe liegt anders: erst weg");
}

#[test]
fn another_window_becoming_the_lowest_changes_the_plan() {
    let d = Arc::new(FakeDesktop::default());
    d.add_wt(Hwnd(11), "A1", Rect::new(0, 0, 800, 600), false);
    d.add_wt(Hwnd(12), "A2", Rect::new(800, 0, 1600, 600), false);
    d.raise(Hwnd(12)).unwrap();
    d.raise(Hwnd(11)).unwrap();
    let mut w = watch(&d);
    w.step();
    d.raise(Hwnd(12)).unwrap();
    assert!(w.step());
    assert_eq!(w.plans[0].below, Hwnd(11));
}

#[test]
fn a_done_agent_brought_to_the_front_glows_as_seen_until_the_deck_takes_over() {
    let d = Arc::new(FakeDesktop::default());
    let mut w = grid(&d);
    w.statuses.write().unwrap().insert("A2".into(), Status::Done);
    w.statuses.write().unwrap().insert("A3".into(), Status::Waiting);
    w.step();
    assert_eq!(w.glows[0].strength, strength(Status::Done));
    assert!(!w.saw(Some(Hwnd(13))), "nur ein fertiger Agent gilt als gesehen");
    assert!(!w.saw(Some(Hwnd(99))), "fremde Fenster zählen nicht");
    assert_eq!((w.unread(Some(Hwnd(12))), w.unread(Some(Hwnd(13)))), (Some("A2"), None));
    assert!(w.saw(Some(Hwnd(12))));
    assert_eq!(w.unread(Some(Hwnd(12))), None, "schon gesehen");
    assert!(w.step(), "ohne auf den Takt des Decks zu warten");
    assert_eq!((w.glows[0].rgb, w.glows[0].strength), (ring_rgb(Status::Idle, true), strength(Status::Idle)));
    w.statuses.write().unwrap().insert("A2".into(), Status::Idle);
    assert!(!w.step(), "das Deck bestätigt: nichts ändert sich");
    w.statuses.write().unwrap().insert("A2".into(), Status::Done);
    assert!(w.step(), "wieder fertig, nachdem das Deck es übernommen hat: wieder grün");
    assert_eq!(w.glows[0].strength, strength(Status::Done));
}

#[test]
fn a_ring_travels_with_its_window_until_its_new_seam_is_painted() {
    let paper = RingPaint::Solid(1);
    let old = Ring { hwnd: Hwnd(1), rect: (0, 0, 640, 1040), width: 2, paint: paper };
    let next = Ring { rect: (640, 0, 1280, 1040), paint: RingPaint::Solid(2), ..old.clone() };
    assert!(!old.moves_to(&next), "die Naht muss neu gemalt werden");
    assert_eq!(old.carried_to(&next), Some(Ring { rect: next.rect, ..old.clone() }));
    assert_eq!(old.carried_to(&Ring { rect: (640, 0, 1300, 1040), ..next }), None, "andere Größe passt nicht");
}
