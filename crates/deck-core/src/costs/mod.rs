//! Tokenkosten je Ticket über die Zeit: die Rechnung hinter dem Kostenfenster neben den
//! Agentenfenstern (`app/src-tauri/src/panel/cost_window.rs`).
//!
//! `price.rs` sagt, was eine Antwort kostet, `line.rs`, welche Tickets eine Zeile eines
//! Transcripts berührt, `ledger.rs` merkt sich die Antworten und rechnet daraus die
//! Ansicht (`view.rs`). Das Lesen der Dateien (inkrementell, im Hintergrund, über alle
//! Konten) macht `deck_services::costs`.

pub mod ledger;
pub mod line;
pub mod price;
pub mod view;

pub use ledger::CostLedger;
pub use line::TicketRules;
pub use price::CostMix;
pub use view::{CostModel, CostRange, CostSeries, CostView};
