//! Arbeiter ohne Fenster (`deck-worker`): die Wirkung zu `deck_core::worker`, gleich unter
//! Windows und auf dem Linux-Server.
//!
//! [`supervise`] führt einen Arbeiter, [`seat`] gibt ihm Platz und Konto, [`control`] sind die
//! Befehle, [`cli`] die Befehlszeile dazu, [`guest`] Aufträge der anderen Seite,
//! [`park`] hält einen an, während sein Chat umzieht, [`sys`] die Traits für alles nach außen. Ihre
//! echten Fassungen stehen je System in `deck_services::worker::real` und
//! `deck_hooks::server::workers`; was beide teilen, in [`child`] und [`ledger`].

pub mod child;
pub mod cli;
pub mod control;
pub mod files;
pub mod guest;
pub mod ledger;
pub mod park;
pub mod places;
mod seat;
pub mod supervise;
pub mod sys;
pub mod watch;

#[cfg(test)]
mod supervise_tests;

#[cfg(test)]
mod control_tests;

#[cfg(test)]
mod seat_tests;

#[cfg(test)]
mod park_tests;
