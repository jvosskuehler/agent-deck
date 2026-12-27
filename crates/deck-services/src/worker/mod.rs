//! Arbeiter ohne Fenster unter Windows: [`real`] sind die echten Fassungen der Traits aus
//! `deck_workers`, [`lost`] setzt nach einem Neustart fort, [`line`] ist die Zeile unter der Eingabe.

pub use deck_workers::{cli, control, files, guest, park, places, supervise, sys, watch};

pub mod line;
pub mod lost;
pub mod real;
