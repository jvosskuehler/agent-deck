//! Die Windows-Terminal-Fenster eines Repo-Blocks gleich groß nebeneinander legen
//! (`deck/ops/wt_tiles.py`). Das Raster rechnet `deck_core::arrange::tile_grid`.
//!
//! Ausgelöst wird es vom [`crate::wt_host::WtHost`], sobald sich die Menge der lebenden
//! Agenten eines Blocks ändert. Von Hand verschobene Fenster bleiben bis dahin liegen.
//! Gefunden wird ein Agentenfenster an seinem TITEL (= Slot-Name). Minimierte bleiben
//! außen vor: wer eines weglegt, will es nicht zurück in die Kachel gezogen bekommen.
//! Monitor ist der des Fensters mit der kleinsten Nummer (das älteste, das der Nutzer
//! am ehesten schon dorthin gezogen hat, wo der Block leben soll).

use std::collections::HashMap;

use deck_core::arrange::{self, max_cols_for, tile_grid};
use deck_core::dock::Area;
use deck_core::group_shadow::ring_px;
use deck_core::wt::{WINDOW_CLASS, slot_from_title};
use deck_win::effects::Desktop;
use deck_win::together::BeforeLift;
use deck_win::{Hwnd, Rect};

/// Die Kachel `(x, y, w, h)` als Fensterfläche: rundum bleibt der Ring frei, in dem die Naht
/// liegt (`deck_core::group_shadow`).
pub(crate) fn tile_rect((x, y, w, h): arrange::Rect, scale: f64) -> Rect {
    let ring = ring_px(scale);
    Rect::from_xywh((x + ring) as i32, (y + ring) as i32, (w - 2 * ring).max(1) as i32, (h - 2 * ring).max(1) as i32)
}

/// Vor dem Legen eines Rasters: den Fenstern den eigenen Schatten nehmen. Ohne ihn
/// zeichnet Windows sie ein paar Pixel kleiner; wer erst legt und dann abstellt, bekommt
/// statt der Naht eine breite Fuge. Ein einzelnes Fenster behält seinen Schatten.
pub(crate) fn flatten(desktop: &dyn Desktop, hwnds: &[Hwnd]) {
    if hwnds.len() > 1 {
        for h in hwnds {
            let _ = desktop.set_shadow(*h, false);
        }
    }
}

#[derive(Debug, Default)]
pub struct WtTiler {
    seen: HashMap<String, Vec<String>>,
}

impl WtTiler {
    /// Die Agenten, mit denen Block `win` zuletzt gekachelt wurde.
    pub fn seen(&self, win: &str) -> Vec<String> {
        self.seen.get(win).cloned().unwrap_or_default()
    }

    /// Leben in Block `win` andere Agenten als beim letzten Blick? Ein leer gewordener
    /// Block braucht keine Kacheln mehr: dann `false`.
    pub fn changed(&mut self, win: &str, slots: &[String]) -> bool {
        if self.seen.get(win).is_some_and(|s| s == slots) {
            return false;
        }
        self.seen.insert(win.to_string(), slots.to_vec());
        !slots.is_empty()
    }
}

/// Fenster des Agenten `slot`, auch minimiert (Fokussieren holt es zurück).
pub fn hwnd_of(desktop: &dyn Desktop, slot: &str) -> Option<Hwnd> {
    desktop
        .class_windows(WINDOW_CLASS)
        .into_iter()
        .find(|w| slot_from_title(Some(&w.title)).as_deref() == Some(slot))
        .map(|w| w.hwnd)
}

/// Lage der (nicht minimierten) Fenster dieser Agenten als Reihen von oben nach unten,
/// je Reihe von links nach rechts. Minimierte und nicht gefundene fehlen. Ein maximiertes
/// zählt an seinem Platz im Raster, sonst gälte es als das erste links oben.
pub fn screen_rows(desktop: &dyn Desktop, slots: &[String]) -> Vec<Vec<String>> {
    let mut wins: Vec<(String, arrange::Rect)> = Vec::new();
    for w in desktop.class_windows(WINDOW_CLASS) {
        let Some(slot) = slot_from_title(Some(&w.title)) else { continue };
        if w.minimized || !slots.contains(&slot) || wins.iter().any(|(s, _)| *s == slot) {
            continue;
        }
        if let Some(r) = desktop.resting_rect(w.hwnd) {
            wins.push((slot, (i64::from(r.left), i64::from(r.top), i64::from(r.width()), i64::from(r.height()))));
        }
    }
    arrange::screen_rows(&wins)
}

/// Wie viele Fenster auf dem Monitor dieses Blocks nebeneinander passen: dieselbe Regel,
/// nach der [`tile`] kachelt. Monitor ist der des Fensters oben links (`rows[0][0]`).
/// 0 = unbekannt (kein Fenster sichtbar).
pub fn screen_cols(desktop: &dyn Desktop, rows: &[Vec<String>]) -> u32 {
    let Some(first) = rows.first().and_then(|r| r.first()) else { return 0 };
    let Some(hwnd) = hwnd_of(desktop, first) else { return 0 };
    let Some(r) = desktop.window_rect(hwnd) else { return 0 };
    let (cx, cy) = r.center();
    let Some(area) = desktop.work_area(cx, cy) else { return 0 };
    max_cols_for(i64::from(area.width()), desktop.scale_of(hwnd)) as u32
}

/// Die Fenster dieser Agenten in Slot-Reihenfolge kacheln. `room` Kacheln am Ende bleiben
/// frei für Fenster, die gleich aufgehen ([`next_tile`] gibt sie ihnen): so rücken die
/// liegenden schon beiseite, bevor das neue erscheint. Liefert die Zahl der gelegten
/// Fenster.
pub fn tile(desktop: &dyn Desktop, slots: &[String], room: usize) -> usize {
    let plan = tile_plan(desktop, slots, room);
    let hwnds: Vec<Hwnd> = plan.iter().map(|(h, _)| *h).collect();
    flatten(desktop, &hwnds);
    // Wer schon liegt, wird nicht angefasst: jedes Legen wartet auf das Terminal, und so
    // lange warten Ränder und Schein der umziehenden Fenster mit. Hier zählt jeder Pixel:
    // ohne Schatten ist ein Fenster 1 bis 2 px kleiner als mit, und das ergäbe eine Lücke.
    plan.iter().filter(|(h, r)| desktop.frame_rect(*h) == Some(*r) || desktop.place(*h, *r).is_ok()).count()
}

/// Wohin [`tile`] die (nicht minimierten) Fenster dieser Agenten legen würde.
pub fn tile_plan(desktop: &dyn Desktop, slots: &[String], room: usize) -> Vec<(Hwnd, Rect)> {
    let mut found: HashMap<String, Hwnd> = HashMap::new();
    for w in desktop.class_windows(WINDOW_CLASS) {
        if let Some(slot) = slot_from_title(Some(&w.title))
            && slots.contains(&slot)
            && !w.minimized
        {
            found.entry(slot).or_insert(w.hwnd);
        }
    }
    let order: Vec<Hwnd> = slots.iter().filter_map(|s| found.get(s).copied()).collect();
    let Some(first) = order.first().copied() else { return Vec::new() };
    let Some(r) = desktop.window_rect(first) else { return Vec::new() };
    let (cx, cy) = r.center();
    let Some(area) = desktop.work_area(cx, cy) else { return Vec::new() };
    let scale = desktop.scale_of(first);
    let cols = max_cols_for(i64::from(area.width()), scale);
    let grid = tile_grid(
        (order.len() + room) as i64,
        (i64::from(area.left), i64::from(area.top), i64::from(area.right), i64::from(area.bottom)),
        cols,
    );
    order.into_iter().zip(grid).map(|(h, cell)| (h, tile_rect(cell, scale))).collect()
}

/// Liegt eines der Fenster sichtbar woanders als geplant, sodass sich ein Vorhang lohnt?
/// Bis auf zwei Pixel genau; [`tile`] selbst legt auf den Pixel.
pub fn needs_moving(desktop: &dyn Desktop, plan: &[(Hwnd, Rect)]) -> bool {
    plan.iter().any(|(h, t)| {
        desktop.frame_rect(*h).is_none_or(|v| {
            (v.left - t.left).abs() > 2
                || (v.top - t.top).abs() > 2
                || (v.right - t.right).abs() > 2
                || (v.bottom - t.bottom).abs() > 2
        })
    })
}

/// Ändert der Plan nur Orte, keine Größen (bis auf zwei Pixel)? Dann muss kein Terminal
/// neu zeichnen, und das Umlegen braucht keinen Vorhang.
pub fn only_moves(desktop: &dyn Desktop, plan: &[(Hwnd, Rect)]) -> bool {
    plan.iter().all(|(h, t)| {
        desktop
            .frame_rect(*h)
            .is_some_and(|v| (v.width() - t.width()).abs() <= 2 && (v.height() - t.height()).abs() <= 2)
    })
}

/// Die Kachel, die [`tile`] einem weiteren Fenster dieses Blocks geben wird, samt
/// Skalierung: dort lässt der Host es gleich aufgehen. `slots` sind die lebenden Agenten
/// in der Reihenfolge, in der gekachelt wird; `ahead` zählt angeforderte Fenster, die
/// noch nicht stehen und vor diesem an die Reihe kommen. Liegt noch keines offen, gilt
/// die Hauptanzeige: dort öffnet Windows ein Fenster ohne Vorgabe.
pub fn next_tile(desktop: &dyn Desktop, slots: &[String], ahead: usize) -> Option<(Rect, f64)> {
    let lying: Vec<Hwnd> = desktop
        .class_windows(WINDOW_CLASS)
        .into_iter()
        .filter(|w| !w.minimized && slot_from_title(Some(&w.title)).is_some_and(|s| slots.contains(&s)))
        .map(|w| w.hwnd)
        .collect();
    let first = slots.iter().find_map(|s| hwnd_of(desktop, s).filter(|h| lying.contains(h)));
    let (area, scale) = match first {
        Some(h) => {
            let (cx, cy) = desktop.window_rect(h)?.center();
            (desktop.work_area(cx, cy)?, desktop.scale_of(h))
        }
        None => desktop.monitors().into_iter().find(|m| m.primary).map(|m| (m.work, m.scale))?,
    };
    let n = lying.len() + ahead + 1;
    let grid = tile_grid(
        n as i64,
        (i64::from(area.left), i64::from(area.top), i64::from(area.right), i64::from(area.bottom)),
        max_cols_for(i64::from(area.width()), scale),
    );
    grid.last().map(|cell| (tile_rect(*cell, scale), scale))
}

/// Der ganze Monitor, auf dem die Mitte von `r` liegt (für den Vorhang beim Öffnen).
pub fn monitor_of(desktop: &dyn Desktop, r: Rect) -> Option<Rect> {
    let (x, y) = r.center();
    desktop
        .monitors()
        .into_iter()
        .min_by_key(|m| Area::new(m.rect.left, m.rect.top, m.rect.right, m.rect.bottom).distance_sq(x, y))
        .map(|m| m.rect)
}

/// Arbeitsfläche und Skalierung des Monitors unter dem Punkt `pos` (Mauszeiger). Steht
/// der Zeiger in einer Lücke zwischen Monitoren, gilt der nächstgelegene, wie
/// `MonitorFromPoint(MONITOR_DEFAULTTONEAREST)` in der Python-Fassung. `None` nur ohne
/// Punkt oder ohne Monitor.
pub fn monitor_under(desktop: &dyn Desktop, pos: Option<(i32, i32)>) -> Option<(Rect, f64)> {
    let (x, y) = pos?;
    desktop
        .monitors()
        .into_iter()
        .min_by_key(|m| Area::new(m.rect.left, m.rect.top, m.rect.right, m.rect.bottom).distance_sq(x, y))
        .map(|m| (m.work, m.scale))
}

/// Taste „alle nach vorn“: die Fenster dieser Agenten, über alle Blöcke hinweg, als EIN
/// Raster auf die Fläche `here` legen (Monitor unter der Maus), in der Reihenfolge, in
/// der sie gerade auf dem Bildschirm liegen.
///
/// Anders als [`tile`] auch die minimierten: sie werden wiederhergestellt, denn wer alle
/// holt, meint alle. Alles in einem Zug ([`Desktop::show_together`]): Wiederherstellen,
/// Legen und über die anderen Fenster Heben, damit der Block auf einmal erscheint.
/// Die Tastatur bekommt keines. Ihre Lage ist der Platz, an den sie zurückkehren würden
/// (`resting_rect`): versteckte Fenster kommen so in der Ordnung von vorher wieder. Ein Raster statt eines je Block, weil sich zwei Blöcke auf demselben
/// Monitor sonst überdecken. Ohne `here` bleiben die Fenster liegen, wo sie sind.
/// Liefert `(Slot, Fenster)` in Raster-Reihenfolge.
pub fn gather(desktop: &dyn Desktop, slots: &[String], here: Option<(Rect, f64)>, before_lift: BeforeLift) -> Vec<(String, Hwnd)> {
    let mut found: HashMap<String, (Hwnd, bool)> = HashMap::new();
    for w in desktop.class_windows(WINDOW_CLASS) {
        if let Some(slot) = slot_from_title(Some(&w.title))
            && slots.contains(&slot)
        {
            found.entry(slot).or_insert((w.hwnd, w.minimized));
        }
    }
    // Reihenfolge im Raster = so, wie die Fenster gerade liegen (zeilenweise von links
    // oben): wer sie von Hand sortiert hat, findet jedes am gewohnten Platz wieder.
    // Das gilt auch für minimierte, über den Platz, den Windows sich für sie merkt; das
    // Deck selbst merkt sich nichts und findet die Ordnung auch nach einem Neustart.
    // Liegen sie als Haufen übereinander (Monitor weg), nach Slot-Nummer
    // ([`arrange::grid_order`]).
    let lying: Vec<(String, arrange::Rect)> = slots
        .iter()
        .filter_map(|s| found.get(s).map(|(h, _)| (s, *h)))
        .filter_map(|(s, h)| desktop.resting_rect(h).map(|r| (s.clone(), r)))
        .map(|(s, r)| (s, (i64::from(r.left), i64::from(r.top), i64::from(r.width()), i64::from(r.height()))))
        .collect();
    let mut names: Vec<String> = arrange::grid_order(&lying);
    for s in slots {
        if !names.contains(s) {
            names.push(s.clone());
        }
    }
    let order: Vec<(String, Hwnd)> = names.iter().filter_map(|s| found.get(s).map(|(h, _)| (s.clone(), *h))).collect();
    let mut moves: Vec<(Hwnd, Option<Rect>)> = order.iter().map(|(_, h)| (*h, None)).collect();
    if let Some((area, scale)) = here.filter(|_| !order.is_empty()) {
        let cols = max_cols_for(i64::from(area.width()), scale);
        let grid = tile_grid(
            order.len() as i64,
            (i64::from(area.left), i64::from(area.top), i64::from(area.right), i64::from(area.bottom)),
            cols,
        );
        flatten(desktop, &order.iter().map(|(_, h)| *h).collect::<Vec<_>>());
        for ((_, target), cell) in moves.iter_mut().zip(grid) {
            *target = Some(tile_rect(cell, scale));
        }
    }
    if !moves.is_empty() {
        let _ = desktop.show_together(&moves, before_lift);
    }
    order
}

/// Taste „alle nach vorn“: [`gather`] auf den Monitor unter `cursor`. Die Tastatur
/// bekommt KEINES: sie bleibt, wo sie war, und kein Fokus-Rahmen springt an. Wer tippen
/// will, klickt in das Terminal, das er meint.
pub fn bring_front(desktop: &dyn Desktop, slots: &[String], cursor: Option<(i32, i32)>, before_lift: BeforeLift) {
    gather(desktop, slots, monitor_under(desktop, cursor), before_lift);
}

/// Liegen alle offenen Fenster dieser Agenten auf dem Monitor unter `cursor` (Mitte des
/// Fensters auf seiner Arbeitsfläche)? Nur dann versteckt die Taste sie; liegen sie
/// woanders, holt sie sie herüber, mit einem Druck statt zweien. Ohne Zeiger `true`:
/// dann bleibt es beim Ein- und Ausblenden.
pub fn on_cursor_monitor(desktop: &dyn Desktop, slots: &[String], cursor: Option<(i32, i32)>) -> bool {
    let Some((work, _)) = monitor_under(desktop, cursor) else { return true };
    desktop
        .class_windows(WINDOW_CLASS)
        .into_iter()
        .filter(|w| !w.minimized && slot_from_title(Some(&w.title)).is_some_and(|s| slots.contains(&s)))
        .filter_map(|w| desktop.window_rect(w.hwnd))
        .all(|r| {
            let (x, y) = r.center();
            work.contains(x, y)
        })
}

/// Ab so vielen Pixeln Überlappung in beiden Richtungen gilt ein Fenster als verdeckt;
/// darunter ist es nur ein Schatten oder Rand des Nachbarn.
const COVER_MIN_PX: i32 = 16;

/// Verdeckt ein Fenster auf `over` eines auf `under`, das in der Z-Ordnung dahinter liegt?
pub fn covers(over: &Rect, under: &Rect) -> bool {
    over.intersect(under).is_some_and(|i| i.width() >= COVER_MIN_PX && i.height() >= COVER_MIN_PX)
}

/// Das vorderste fremde Fenster, das über einem dieser Agenten liegt und ihn verdeckt.
/// `None` = alle offenen Agenten liegen frei. Egal, wem die Tastatur gehört: ein Fenster,
/// das sich ungefragt davorgelegt hat (ein Browser, den ein Agent öffnete), zählt genauso
/// wie eines, in das man selbst gegangen ist. Agenten untereinander zählen nicht.
pub fn coverer(desktop: &dyn Desktop, slots: &[String]) -> Option<Hwnd> {
    let agents: Vec<Hwnd> = desktop
        .class_windows(WINDOW_CLASS)
        .into_iter()
        .filter(|w| !w.minimized && slot_from_title(Some(&w.title)).is_some_and(|s| slots.contains(&s)))
        .map(|w| w.hwnd)
        .collect();
    let mut above: Vec<(Hwnd, Rect)> = Vec::new();
    for (h, r) in desktop.solid_windows() {
        if !agents.contains(&h) {
            above.push((h, r));
            continue;
        }
        let hit = above.iter().find(|(_, a)| covers(a, &r));
        if let Some((over, _)) = hit {
            return Some(*over);
        }
    }
    None
}

/// Liegen die Fenster all dieser Agenten offen, also keines minimiert? Dann versteckt
/// der nächste Druck der Taste sie, sonst holt er sie. Ohne ein einziges Fenster `false`.
pub fn all_open(desktop: &dyn Desktop, slots: &[String]) -> bool {
    let wins: Vec<bool> = desktop
        .class_windows(WINDOW_CLASS)
        .into_iter()
        .filter(|w| slot_from_title(Some(&w.title)).is_some_and(|s| slots.contains(&s)))
        .map(|w| w.minimized)
        .collect();
    !wins.is_empty() && wins.iter().all(|m| !m)
}

/// Taste „alle nach vorn“, zweiter Druck: erst zurück in das Fenster `back`, aus dem man
/// kam, dann die Fenster dieser Agenten minimieren. In dieser Reihenfolge, damit die
/// Tastatur schon im Ausgangsfenster ist und nicht von Terminal zu Terminal wandert.
/// Alle in einem Zug ([`Desktop::hide_together`]), damit der Block auf einmal verschwindet.
pub fn hide(desktop: &dyn Desktop, slots: &[String], back: Option<Hwnd>, before_lift: BeforeLift) {
    let open: Vec<Hwnd> = desktop
        .class_windows(WINDOW_CLASS)
        .into_iter()
        .filter(|w| !w.minimized && slot_from_title(Some(&w.title)).is_some_and(|s| slots.contains(&s)))
        .map(|w| w.hwnd)
        .collect();
    if open.is_empty() {
        if let Some(h) = back {
            let _ = desktop.focus(h);
        }
        return;
    }
    let _ = desktop.hide_together(&open, back, before_lift);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::FakeDesktop;
    use deck_win::together::nothing;

    #[test]
    fn tiled_windows_lose_their_own_shadow_and_a_single_one_keeps_it() {
        let d = FakeDesktop::default();
        d.add_wt(Hwnd(11), "A1", Rect::new(0, 0, 10, 10), false);
        tile(&d, &["A1".into()], 0);
        assert!(d.shadows().is_empty(), "ein Fenster allein behält seinen Schatten");
        d.add_wt(Hwnd(12), "A2", Rect::new(0, 0, 10, 10), false);
        tile(&d, &["A1".into(), "A2".into()], 0);
        assert_eq!(d.shadows(), vec![(Hwnd(11), false), (Hwnd(12), false)]);
    }

    #[test]
    fn a_window_a_pixel_or_two_off_is_laid_exactly_and_one_in_place_is_left_alone() {
        let d = FakeDesktop::default();
        d.add_wt(Hwnd(11), "A1", Rect::new(2, 2, 958, 1038), false);
        d.add_wt(Hwnd(12), "A2", Rect::new(964, 2, 1916, 1036), false);
        let slots: Vec<String> = vec!["A1".into(), "A2".into()];
        assert!(!needs_moving(&d, &tile_plan(&d, &slots, 0)), "dafür braucht es keinen Vorhang");
        tile(&d, &slots, 0);
        assert_eq!(d.placed(), [(Hwnd(12), Rect::new(962, 2, 1918, 1038))]);
    }

    #[test]
    fn hiding_goes_back_first_and_then_minimizes_only_the_agents_that_lie_open() {
        let d = FakeDesktop::default();
        d.add_wt(Hwnd(11), "A1", Rect::new(0, 0, 800, 600), false);
        d.add_wt(Hwnd(12), "A2", Rect::new(0, 0, 800, 600), true);
        d.add_wt(Hwnd(14), "Einstellungen", Rect::new(0, 0, 10, 10), false);
        let slots: Vec<String> = vec!["A1".into(), "A2".into()];
        assert!(!all_open(&d, &slots), "A2 ist minimiert");
        assert!(!all_open(&d, &["C1".into()]), "kein Fenster");
        hide(&d, &slots, Some(Hwnd(500)), &nothing);
        assert_eq!(d.focused(), [Hwnd(500)]);
        assert_eq!(d.minimized(), [Hwnd(11)]);
    }

    #[test]
    fn gather_lays_all_agents_as_one_grid_under_the_mouse_and_restores_minimized() {
        let d = FakeDesktop::default();
        d.add_monitor(Rect::new(1920, 0, 4320, 1200), Rect::new(1920, 0, 4320, 1160), 1.0);
        d.add_wt(Hwnd(11), "A1", Rect::new(0, 0, 800, 600), false);
        d.add_wt(Hwnd(21), "B1", Rect::new(0, 0, 800, 600), true);
        d.add_wt(Hwnd(12), "A2", Rect::new(0, 0, 800, 600), false);
        let here = monitor_under(&d, Some((2000, 100)));
        assert_eq!(here, Some((Rect::new(1920, 0, 4320, 1160), 1.0)));
        let got = gather(&d, &["A1".into(), "A2".into(), "B1".into()], here, &nothing);
        assert_eq!(got, [("A1".into(), Hwnd(11)), ("A2".into(), Hwnd(12)), ("B1".into(), Hwnd(21))]);
        assert_eq!(d.restored(), [Hwnd(21)]);
        assert_eq!(
            d.placed(),
            [
                (Hwnd(11), Rect::new(1922, 2, 2718, 1158)),
                (Hwnd(12), Rect::new(2722, 2, 3518, 1158)),
                (Hwnd(21), Rect::new(3522, 2, 4318, 1158)),
            ]
        );
    }

    #[test]
    fn gather_keeps_the_order_the_windows_lie_in_and_a_minimized_one_returns_to_its_place() {
        let d = FakeDesktop::default();
        d.add_wt(Hwnd(11), "A1", Rect::new(800, 0, 1600, 500), false);
        d.add_wt(Hwnd(12), "A2", Rect::new(0, 500, 800, 1000), false);
        d.add_wt(Hwnd(13), "A3", Rect::new(0, 0, 800, 500), false);
        d.add_wt(Hwnd(14), "A4", Rect::new(800, 500, 1600, 1000), true);
        let slots: Vec<String> = ["A4", "A1", "A2", "A3"].map(String::from).into();
        let got = gather(&d, &slots, monitor_under(&d, Some((10, 10))), &nothing);
        let names: Vec<&str> = got.iter().map(|(s, _)| s.as_str()).collect();
        assert_eq!(names, ["A3", "A1", "A2", "A4"]);
        assert_eq!(d.placed().iter().map(|(h, _)| *h).collect::<Vec<_>>(), [Hwnd(13), Hwnd(11), Hwnd(12), Hwnd(14)]);
    }

    #[test]
    fn gather_sorts_a_pile_by_slot_number() {
        // Nach dem Umschalten am KVM liegen alle übereinander auf einem Monitor.
        let d = FakeDesktop::default();
        d.add_wt(Hwnd(20), "B20", Rect::new(0, 0, 1200, 800), false);
        d.add_wt(Hwnd(5), "B5", Rect::new(100, 50, 1300, 850), false);
        d.add_wt(Hwnd(23), "B23", Rect::new(40, 20, 1240, 820), false);
        d.add_wt(Hwnd(14), "B14", Rect::new(300, 100, 1500, 900), true);
        let slots: Vec<String> = ["B20", "B23", "B14", "B5"].map(String::from).into();
        let got = gather(&d, &slots, monitor_under(&d, Some((10, 10))), &nothing);
        let names: Vec<&str> = got.iter().map(|(s, _)| s.as_str()).collect();
        assert_eq!(names, ["B5", "B14", "B20", "B23"]);
    }

    #[test]
    fn fetching_lays_all_agents_on_top_and_gives_none_the_keyboard() {
        let d = FakeDesktop::default();
        d.add_wt(Hwnd(11), "A1", Rect::new(0, 0, 800, 600), false);
        d.add_wt(Hwnd(12), "A2", Rect::new(0, 0, 800, 600), false);
        d.add_wt(Hwnd(13), "A3", Rect::new(0, 0, 800, 600), false);
        d.set_foreground(Hwnd(500), "Editor", "Notepad");
        let slots: Vec<String> = vec!["A1".into(), "A2".into(), "A3".into()];
        assert_eq!(coverer(&d, &slots), Some(Hwnd(500)), "der Editor liegt noch obenauf");
        bring_front(&d, &slots, Some((10, 10)), &nothing);
        assert!(d.focused().is_empty(), "keines bekommt die Tastatur");
        assert_eq!(d.raised(), [Hwnd(13), Hwnd(12), Hwnd(11)]);
        assert_eq!(d.placed().len(), 3);
        assert_eq!(coverer(&d, &slots), None);
        d.set_foreground(Hwnd(500), "Editor", "Notepad");
        assert_eq!(coverer(&d, &slots), Some(Hwnd(500)), "zurück im Editor: er liegt wieder darüber");
    }

    #[test]
    fn agents_on_another_monitor_than_the_mouse_are_not_where_the_key_hides_them() {
        let d = FakeDesktop::default();
        d.add_monitor(Rect::new(1920, 0, 4320, 1200), Rect::new(1920, 0, 4320, 1160), 1.0);
        d.add_wt(Hwnd(11), "A1", Rect::new(0, 0, 960, 1040), false);
        d.add_wt(Hwnd(12), "A2", Rect::new(960, 0, 1920, 1040), false);
        d.add_wt(Hwnd(13), "A3", Rect::new(3000, 0, 3800, 600), true);
        let slots: Vec<String> = vec!["A1".into(), "A2".into(), "A3".into()];
        assert!(on_cursor_monitor(&d, &slots, Some((500, 500))), "minimierte zählen nicht");
        assert!(!on_cursor_monitor(&d, &slots, Some((2500, 500))));
        assert!(on_cursor_monitor(&d, &slots, None), "ohne Zeiger: wie bisher ein- und ausblenden");
        d.move_wt(Hwnd(12), Rect::new(1800, 0, 2700, 1040));
        assert!(!on_cursor_monitor(&d, &slots, Some((500, 500))), "eines liegt schon drüben");
    }

    #[test]
    fn a_mouse_between_monitors_picks_the_nearest_one() {
        let d = FakeDesktop::default();
        d.add_monitor(Rect::new(2000, 0, 4400, 1200), Rect::new(2000, 0, 4400, 1160), 1.25);
        // Lücke 1920..2000: 1990 liegt näher am rechten Monitor, 1930 am linken.
        assert_eq!(monitor_under(&d, Some((1990, 500))), Some((Rect::new(2000, 0, 4400, 1160), 1.25)));
        assert_eq!(monitor_under(&d, Some((1930, 500))), Some((Rect::new(0, 0, 1920, 1040), 1.0)));
        assert_eq!(monitor_under(&d, Some((-5000, -5000))), Some((Rect::new(0, 0, 1920, 1040), 1.0)));
    }

    #[test]
    fn without_a_mouse_position_nothing_moves() {
        let d = FakeDesktop::default();
        d.add_wt(Hwnd(11), "A1", Rect::new(0, 0, 800, 600), false);
        assert_eq!(monitor_under(&d, None), None);
        assert_eq!(gather(&d, &["A1".into()], None, &nothing), [("A1".into(), Hwnd(11))]);
        assert!(d.placed().is_empty());
    }

    #[test]
    fn screen_rows_read_the_real_window_positions_and_skip_minimized() {
        let d = FakeDesktop::default();
        d.add_wt(Hwnd(11), "A1", Rect::new(1280, 0, 2560, 720), false);
        d.add_wt(Hwnd(12), "A2", Rect::new(0, 0, 1280, 720), false);
        d.add_wt(Hwnd(13), "A3", Rect::new(0, 720, 1280, 1440), false);
        d.add_wt(Hwnd(14), "A4", Rect::new(0, 0, 10, 10), true);
        d.add_wt(Hwnd(21), "B1", Rect::new(0, 0, 10, 10), false);
        let rows = screen_rows(&d, &["A1".into(), "A2".into(), "A3".into(), "A4".into()]);
        assert_eq!(rows, [vec!["A2", "A1"], vec!["A3"]]);
        // Arbeitsfläche der Attrappe: 1920 breit, Faktor 1 = drei Fenster nebeneinander.
        assert_eq!(screen_cols(&d, &rows), 3);
        assert_eq!(screen_cols(&d, &[]), 0);
    }

    #[test]
    fn the_next_window_gets_the_tile_the_grid_will_give_it() {
        let d = FakeDesktop::default();
        let none: Vec<String> = Vec::new();
        // Leerer Block: die ganze Arbeitsfläche der Hauptanzeige.
        assert_eq!(next_tile(&d, &none, 0), Some((Rect::new(2, 2, 1918, 1038), 1.0)));
        d.add_wt(Hwnd(11), "A1", Rect::new(2, 2, 1918, 1038), false);
        d.add_wt(Hwnd(12), "A2", Rect::new(0, 0, 800, 600), true);
        let slots: Vec<String> = vec!["A1".into(), "A2".into()];
        // Das minimierte A2 kachelt nicht mit: zwei Spalten, das neue rechts.
        assert_eq!(next_tile(&d, &slots, 0), Some((Rect::new(962, 2, 1918, 1038), 1.0)));
        // Ein zweites, gleich hinterher angefordertes: drei Spalten, ganz rechts.
        assert_eq!(next_tile(&d, &slots, 1), Some((Rect::new(1282, 2, 1918, 1038), 1.0)));
    }

    #[test]
    fn swapping_places_of_equal_tiles_only_moves_and_a_new_size_does_not() {
        let d = FakeDesktop::default();
        d.add_wt(Hwnd(11), "A1", Rect::new(2, 2, 958, 1038), false);
        d.add_wt(Hwnd(12), "A2", Rect::new(962, 2, 1918, 1038), false);
        let swapped = tile_plan(&d, &["A2".into(), "A1".into()], 0);
        assert!(only_moves(&d, &swapped));
        let three = tile_plan(&d, &["A1".into(), "A2".into()], 1);
        assert!(!only_moves(&d, &three), "Platz für ein drittes: schmaler");
    }

    #[test]
    fn a_block_is_retiled_only_when_its_agents_change() {
        let mut t = WtTiler::default();
        let a = vec!["A1".to_string()];
        assert!(t.changed("A", &a));
        assert!(!t.changed("A", &a));
        assert!(t.changed("A", &["A1".into(), "A2".into()]));
        assert!(!t.changed("A", &[]), "leerer Block: nichts zu kacheln");
    }

    #[test]
    fn agents_are_laid_side_by_side_on_the_monitor_of_the_first() {
        let d = FakeDesktop::default();
        d.add_wt(Hwnd(11), "A1", Rect::new(0, 0, 800, 600), false);
        d.add_wt(Hwnd(12), "A2", Rect::new(100, 100, 900, 700), false);
        d.add_wt(Hwnd(13), "A3", Rect::new(100, 100, 900, 700), true);
        d.add_wt(Hwnd(14), "Einstellungen", Rect::new(0, 0, 10, 10), false);
        let n = tile(&d, &["A1".into(), "A2".into(), "A3".into()], 0);
        assert_eq!(n, 2, "minimierte bleiben liegen");
        let placed = d.placed();
        // Rundum bleibt je Kachel der Ring frei (2 px bei 100 %).
        assert_eq!(placed[0], (Hwnd(11), Rect::new(2, 2, 958, 1038)));
        assert_eq!(placed[1], (Hwnd(12), Rect::new(962, 2, 1918, 1038)));
        assert_eq!(hwnd_of(&d, "A3"), Some(Hwnd(13)));
    }

    #[test]
    fn lying_agents_make_room_before_the_new_window_opens() {
        let d = FakeDesktop::default();
        d.add_wt(Hwnd(11), "A1", Rect::new(0, 0, 1919, 1039), false);
        let slots: Vec<String> = vec!["A1".into()];
        // Die freie Kachel ist genau die, in der das neue Fenster aufgeht.
        let (spot, _) = next_tile(&d, &slots, 0).unwrap();
        assert_eq!(tile(&d, &slots, 1), 1);
        assert_eq!(d.placed()[0], (Hwnd(11), Rect::new(2, 2, 958, 1038)));
        assert_eq!(spot, Rect::new(962, 2, 1918, 1038), "rechts neben A1, Statusring frei");
    }
}
