//! Arbeiter ohne Fenster (`deck-worker`): die Wirkung zu `deck_core::worker`.
//!
//! [`supervise`] führt einen Arbeiter, [`seat`] gibt ihm Platz und Konto, [`control`] sind die Befehle,
//! [`lost`] setzt nach einem Neustart fort, [`sys`] die Traits
//! für alles nach außen, [`real`] ihre echten Fassungen.

pub mod control;
pub mod files;
pub mod lost;
pub mod places;
pub mod real;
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
