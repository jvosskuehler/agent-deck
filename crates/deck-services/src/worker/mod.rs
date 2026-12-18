//! Arbeiter ohne Fenster (`deck-worker`): die Wirkung zu `deck_core::worker`.
//!
//! [`supervise`] führt einen Arbeiter, [`control`] sind die Befehle, [`sys`] die Traits
//! für alles nach außen, [`real`] ihre echten Fassungen.

pub mod control;
pub mod files;
pub mod places;
pub mod real;
pub mod supervise;
pub mod sys;

#[cfg(test)]
mod supervise_tests;

#[cfg(test)]
mod control_tests;
