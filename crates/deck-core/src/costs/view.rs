//! Die Kostenansicht, wie die Oberfläche sie bekommt (`deck://costs`, `get_costs`), und
//! die Zeiträume, in die der Ledger rechnet.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::price::CostMix;

pub(crate) struct RangeSpec {
    pub key: &'static str,
    pub step_s: f64,
    pub buckets: usize,
}

/// Die Zeiträume der Ansicht: letzte Stunde in Minuten, 24 Stunden in Viertelstunden,
/// 7 Tage in Stunden, 30 Tage in Viertel-Tagen.
pub(crate) const RANGES: [RangeSpec; 4] = [
    RangeSpec { key: "h1", step_s: 60.0, buckets: 60 },
    RangeSpec { key: "d1", step_s: 900.0, buckets: 96 },
    RangeSpec { key: "w1", step_s: 3_600.0, buckets: 168 },
    RangeSpec { key: "m1", step_s: 21_600.0, buckets: 120 },
];

/// Eine Reihe: ein Ticket über die Eimer eines Zeitraums.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CostSeries {
    /// Ticket; `""` = ohne Ticket.
    pub ticket: String,
    /// Kosten je Eimer (Input-Tokens von Opus 5.5).
    pub values: Vec<f64>,
    /// Zusammensetzung über den ganzen Zeitraum.
    pub mix: CostMix,
}

/// Anteil eines Modells an einem Zeitraum.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CostModel {
    pub model: String,
    pub value: f64,
}

/// Ein Zeitraum.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CostRange {
    /// `h1`, `d1`, `w1`, `m1`.
    pub key: String,
    /// Beginn jedes Eimers (Unix-Sekunden).
    pub starts: Vec<f64>,
    pub step_s: f64,
    /// Größte zuerst.
    pub series: Vec<CostSeries>,
    /// Kosten im gleich langen Zeitraum davor.
    pub prev: f64,
    /// Größte zuerst.
    pub models: Vec<CostModel>,
}

/// Die Kostenansicht.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CostView {
    pub ranges: Vec<CostRange>,
    /// Tickets mit eigener Farbe, in Farbreihenfolge (höchstens acht).
    pub colored: Vec<String>,
    /// Älteste Antwort der letzten 30 Tage (die Transcripts reichen nicht weiter zurück).
    pub first_at: Option<f64>,
    /// Stand (Unix-Sekunden).
    pub stand: f64,
}
