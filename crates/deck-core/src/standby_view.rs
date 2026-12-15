//! Anzeigemodell der Standby-Ablage: was die Bühne über dem Agentenmonitor zeichnet.
//!
//! Fertig gerechnet wie `view.rs`: Lagen in CSS-Pixeln relativ zur Bühne (ihre linke obere
//! Ecke ist die der Arbeitsfläche), Texte in der Sprache der Oberfläche. Die Oberfläche
//! rechnet nichts nach.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::dock::Area;
use crate::standby::{self, Hover, Origin, Parked, Side, Target};
use crate::view::Status;

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StandbyView {
    pub left: StandbySide,
    pub right: StandbySide,
    /// Info-Karte der Marke unter dem Zeiger.
    pub card: Option<StandbyCard>,
    /// Griff oben mittig am Fenster unter dem Zeiger.
    pub grip: Option<StandbyGrip>,
    /// Umriss des Landeplatzes im Raster beim Ziehen.
    pub outline: Option<StandbyOutline>,
    pub dragging: bool,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StandbySide {
    pub marks: Vec<StandbyMark>,
    /// Die Marken sind ausgefahren (Zeiger am Rand oder ein Fenster wird gezogen).
    pub out: bool,
    /// Freier Platz für das gezogene Fenster.
    pub ghost: Option<StandbyGhost>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StandbyMark {
    pub slot: String,
    pub status: Status,
    /// Oberkante in der Bühne.
    pub y: f64,
    /// Ihre Karte ist offen.
    pub on: bool,
    /// Meldet sich („fertig“ oder Rückfrage) und wurde noch nicht angesehen.
    pub blink: bool,
    /// Gemeldeter Fortschritt in Prozent; `None` = der Streifen ist voll.
    pub progress: Option<u8>,
    /// Wird gerade herausgezogen.
    pub lifted: bool,
    /// Ihr Chat kehrt gerade ins Raster zurück: die Marke klappt weg.
    pub leaving: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StandbyGhost {
    pub slot: String,
    pub status: Status,
    pub y: f64,
    /// Loslassen legt hier ab.
    pub hot: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StandbyRow {
    pub label: String,
    pub text: String,
}

/// Eine Zeile „Was läuft“.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StandbyBar {
    pub label: String,
    pub value: String,
    /// `count`: gezählter Balken, `wait`: Lauflicht, `steady`: Dauerläufer ohne Balken.
    pub kind: String,
    pub percent: u8,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StandbySegment {
    /// Zeitanteil des Schritts (beliebige Einheit, die Oberfläche teilt danach auf).
    pub share: u32,
    /// `done`, `current` oder `open`.
    pub state: String,
}

/// Angesagte Schritte eines arbeitenden Agenten.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StandbyPlan {
    pub step: String,
    pub rest: String,
    pub percent: String,
    pub count: String,
    pub segments: Vec<StandbySegment>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StandbyCard {
    /// `left` oder `right`.
    pub side: String,
    pub slot: String,
    pub status: Status,
    /// Mitte (y) der Marke, an der die Karte hängt.
    pub y: f64,
    pub title: String,
    /// Ticket und PR, schon zusammengesetzt („DEMO-4116 #347“), leer = keins.
    pub refs: String,
    pub since: String,
    /// Eine Zeile zum Stand, wenn weder Plan noch Balken etwas sagen.
    pub stand: String,
    pub plan: Option<StandbyPlan>,
    pub bars: Vec<StandbyBar>,
    pub rows: Vec<StandbyRow>,
    pub cache: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StandbyGrip {
    pub slot: String,
    /// Mitte (x) und Oberkante des Fensters.
    pub x: f64,
    pub y: f64,
    pub status: Status,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StandbyOutline {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub status: Status,
}

/// Was das Deck über einen Slot weiß (aus Kachel und Diensten).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SlotInfo {
    pub status: Option<Status>,
    pub title: String,
    pub refs: String,
    pub cache: Option<String>,
    pub rows: Vec<StandbyRow>,
    pub plan: Option<StandbyPlan>,
    pub bars: Vec<StandbyBar>,
    pub progress: Option<u8>,
}

/// Ein laufender Zug.
#[derive(Debug, Clone, PartialEq)]
pub struct DragScene {
    pub slot: String,
    pub origin: Origin,
    pub target: Target,
    /// Landeplatz im Raster (Bildschirmpixel), wenn es einen gibt.
    pub outline: Option<Area>,
}

pub struct Scene<'a> {
    pub parked: &'a Parked,
    pub hover: &'a Hover,
    pub drag: Option<&'a DragScene>,
    /// Slot, der gerade per Doppelklick oder Taste ins Raster zurückfliegt.
    pub returning: Option<&'a str>,
    /// Slot und Fensterfläche unter dem Zeiger, wenn der Griff zu sehen ist.
    pub grip: Option<(&'a str, Area)>,
    pub work: Area,
    pub scale: f64,
    pub now: f64,
    pub english: bool,
    pub info: &'a BTreeMap<String, SlotInfo>,
}

fn status_of(info: &BTreeMap<String, SlotInfo>, slot: &str) -> Status {
    info.get(slot).and_then(|i| i.status).unwrap_or(Status::Idle)
}

fn alert(s: Status) -> bool {
    matches!(s, Status::Waiting | Status::Done)
}

/// Blinkt die Marke von `slot`? Sie meldet sich und wurde noch nicht angesehen.
pub fn blinks(parked: &Parked, info: &BTreeMap<String, SlotInfo>, slot: &str) -> bool {
    alert(status_of(info, slot)) && !parked.seen.contains(slot)
}

/// „seit 12 min“, „seit 3 Std.“, „seit 2 Tagen“.
pub fn since_text(seconds: f64, english: bool) -> String {
    let m = (seconds / 60.0).floor().max(0.0) as i64;
    let (h, d) = (m / 60, m / 1440);
    match (english, m) {
        (false, 0) => "gerade eben".into(),
        (true, 0) => "just now".into(),
        (false, _) if d >= 2 => format!("seit {d} Tagen"),
        (false, _) if d == 1 => "seit 1 Tag".into(),
        (false, _) if h >= 1 => format!("seit {h} Std."),
        (false, _) => format!("seit {m} min"),
        (true, _) if d >= 1 => format!("for {d} d"),
        (true, _) if h >= 1 => format!("for {h} h"),
        (true, _) => format!("for {m} min"),
    }
}

fn stand_text(side: Side, status: Status, english: bool) -> &'static str {
    match (side, status, english) {
        (Side::Right, _, false) => "wartet auf dich",
        (Side::Right, _, true) => "waiting for you",
        (_, Status::Thinking, false) => "arbeitet",
        (_, Status::Thinking, true) => "working",
        (_, Status::Waiting, false) => "Rückfrage offen",
        (_, Status::Waiting, true) => "question open",
        (_, Status::Done, false) => "fertig, ungelesen",
        (_, Status::Done, true) => "done, unread",
        (_, _, false) => "nichts läuft mehr",
        (_, _, true) => "nothing running",
    }
}

fn side_view(sc: &Scene, side: Side) -> StandbySide {
    let list = sc.parked.list(side);
    let css = |y: i32| f64::from(y - sc.work.top) / sc.scale;
    // Beim Ziehen fährt die andere Seite (aus dem Raster: beide) aus und macht Platz.
    let ghost_slot = sc.drag.filter(|d| d.origin != Origin::Parked(side)).map(|d| d.slot.as_str());
    let (n, ghost_idx) = match ghost_slot {
        Some(slot) => (list.len() + 1, Some(sc.parked.index_with(side, slot))),
        None => (list.len(), None),
    };
    let marks = list
        .iter()
        .enumerate()
        .map(|(i, slot)| {
            let idx = i + usize::from(ghost_idx.is_some_and(|g| g <= i));
            let status = status_of(sc.info, slot);
            StandbyMark {
                slot: slot.clone(),
                status,
                y: css(standby::mark_top(sc.work, idx, n, sc.scale)),
                on: sc.drag.is_none() && sc.hover.peek.as_deref() == Some(slot.as_str()),
                blink: blinks(sc.parked, sc.info, slot),
                progress: sc.info.get(slot).and_then(|i| i.progress),
                lifted: sc.drag.is_some_and(|d| d.slot == *slot) || sc.returning == Some(slot.as_str()),
                leaving: sc.returning == Some(slot.as_str()),
            }
        })
        .collect();
    let ghost = ghost_slot.zip(ghost_idx).map(|(slot, idx)| StandbyGhost {
        slot: slot.to_string(),
        status: status_of(sc.info, slot),
        y: css(standby::mark_top(sc.work, idx, n, sc.scale)),
        hot: sc.drag.is_some_and(|d| d.target == Target::Park(side)),
    });
    StandbySide { marks, out: ghost.is_some() || (sc.drag.is_none() && sc.hover.near == Some(side)), ghost }
}

fn card_view(sc: &Scene) -> Option<StandbyCard> {
    if sc.drag.is_some() {
        return None;
    }
    let side = sc.hover.near?;
    let slot = sc.hover.peek.as_ref()?;
    let list = sc.parked.list(side);
    let idx = list.iter().position(|s| s == slot)?;
    let info = sc.info.get(slot).cloned().unwrap_or_default();
    let status = info.status.unwrap_or(Status::Idle);
    let lain = sc.parked.since.get(slot).map_or(0.0, |t| sc.now - t);
    Some(StandbyCard {
        side: side.as_str().into(),
        slot: slot.clone(),
        status,
        y: f64::from(standby::mark_center(sc.work, idx, list.len(), sc.scale) - sc.work.top) / sc.scale,
        title: info.title,
        refs: info.refs,
        since: since_text(lain, sc.english),
        stand: stand_text(side, status, sc.english).into(),
        plan: if side == Side::Left { info.plan } else { None },
        bars: if side == Side::Left { info.bars } else { Vec::new() },
        rows: info.rows,
        cache: info.cache,
    })
}

pub fn build(sc: &Scene) -> StandbyView {
    let css_x = |x: i32| f64::from(x - sc.work.left) / sc.scale;
    let css_y = |y: i32| f64::from(y - sc.work.top) / sc.scale;
    StandbyView {
        left: side_view(sc, Side::Left),
        right: side_view(sc, Side::Right),
        card: card_view(sc),
        grip: sc.grip.filter(|_| sc.drag.is_none()).map(|(slot, win)| StandbyGrip {
            slot: slot.to_string(),
            x: css_x((win.left + win.right) / 2),
            y: css_y(win.top),
            status: status_of(sc.info, slot),
        }),
        outline: sc.drag.and_then(|d| {
            d.outline.map(|a| StandbyOutline {
                x: css_x(a.left),
                y: css_y(a.top),
                w: f64::from(a.width()) / sc.scale,
                h: f64::from(a.height()) / sc.scale,
                status: status_of(sc.info, &d.slot),
            })
        }),
        dragging: sc.drag.is_some(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORK: Area = Area::new(0, 0, 1920, 1032);

    fn info(pairs: &[(&str, Status)]) -> BTreeMap<String, SlotInfo> {
        pairs.iter().map(|(s, st)| (s.to_string(), SlotInfo { status: Some(*st), ..SlotInfo::default() })).collect()
    }

    fn scene<'a>(parked: &'a Parked, hover: &'a Hover, drag: Option<&'a DragScene>, info: &'a BTreeMap<String, SlotInfo>) -> Scene<'a> {
        Scene { parked, hover, drag, returning: None, grip: None, work: WORK, scale: 1.0, now: 7200.0, english: false, info }
    }

    #[test]
    fn a_finished_runner_blinks_until_it_was_looked_at() {
        let mut p = Parked::default();
        p.park("A8", Side::Left, 0.0);
        let i = info(&[("A8", Status::Done)]);
        let h = Hover::default();
        assert!(build(&scene(&p, &h, None, &i)).left.marks[0].blink);
        p.seen.insert("A8".into());
        assert!(!build(&scene(&p, &h, None, &i)).left.marks[0].blink);
    }

    #[test]
    fn dragging_from_the_grid_opens_a_free_place_on_both_sides_in_number_order() {
        let mut p = Parked::default();
        p.park("A7", Side::Left, 0.0);
        p.park("A8", Side::Left, 0.0);
        let i = info(&[("A3", Status::Thinking)]);
        let h = Hover::default();
        let d = DragScene { slot: "A3".into(), origin: Origin::Grid, target: Target::Park(Side::Left), outline: None };
        let v = build(&scene(&p, &h, Some(&d), &i));
        let ghost = v.left.ghost.expect("freier Platz links");
        assert!(ghost.hot);
        assert!(ghost.y < v.left.marks[0].y, "A3 steht über A7");
        assert!(v.left.out && v.right.out);
        assert!(!v.right.ghost.expect("freier Platz rechts").hot);
    }

    #[test]
    fn a_mark_pulled_out_keeps_its_place_and_only_the_other_side_makes_room() {
        let mut p = Parked::default();
        p.park("A7", Side::Left, 0.0);
        let i = info(&[]);
        let h = Hover::default();
        let d = DragScene { slot: "A7".into(), origin: Origin::Parked(Side::Left), target: Target::Insert(0), outline: Some(Area::new(0, 0, 960, 1032)) };
        let v = build(&scene(&p, &h, Some(&d), &i));
        assert!(v.left.ghost.is_none());
        assert!(v.left.marks[0].lifted);
        assert!(!v.left.marks[0].leaving, "herausgezogen kann sie noch zurück in die Ablage");
        assert!(v.right.ghost.is_some());
        assert_eq!(v.outline.map(|o| o.w), Some(960.0));
    }

    #[test]
    fn only_the_mark_of_a_returning_chat_folds_away() {
        let mut p = Parked::default();
        p.park("A7", Side::Left, 0.0);
        p.park("A8", Side::Left, 0.0);
        let (i, h) = (info(&[]), Hover::default());
        let mut sc = scene(&p, &h, None, &i);
        sc.returning = Some("A7");
        let v = build(&sc);
        assert_eq!(v.left.marks.iter().map(|m| (m.slot.as_str(), m.leaving)).collect::<Vec<_>>(), [("A7", true), ("A8", false)]);
    }

    #[test]
    fn the_card_tells_how_long_the_chat_has_been_lying() {
        let mut p = Parked::default();
        p.park("A9", Side::Right, 0.0);
        let i = info(&[("A9", Status::Idle)]);
        let h = Hover::opened(Side::Right, "A9");
        let card = build(&scene(&p, &h, None, &i)).card.expect("Karte");
        assert_eq!(card.since, "seit 2 Std.");
        assert_eq!(card.stand, "wartet auf dich");
        assert_eq!(since_text(30.0, false), "gerade eben");
        assert_eq!(since_text(3.0 * 86400.0, false), "seit 3 Tagen");
    }
}
