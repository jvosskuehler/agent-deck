//! Schriftglättung der Agentenfenster dem Thema nachführen (`deck_services::wt_sharp`):
//! dunkel ClearType, hell Graustufen mit Shader.

use std::sync::atomic::{AtomicU8, Ordering};

use deck_services::wt_sharp::{Done, apply};

use crate::applog::note;

/// 0 = noch nichts gesetzt, 1 = hell, 2 = dunkel.
static LAST: AtomicU8 = AtomicU8::new(0);

/// Jeden Takt aufrufbar: tut nur beim Start und bei einem Wechsel des Themas etwas.
pub fn follow(light: bool) {
    let now = if light { 1 } else { 2 };
    if LAST.swap(now, Ordering::SeqCst) == now || cfg!(test) {
        return;
    }
    let which = if light { "hell, Graustufen mit Shader" } else { "dunkel, ClearType" };
    match apply(light) {
        Ok(Done::Written) => note(format!("Schriftglättung der Agentenfenster: {which}")),
        Ok(Done::Blocked) => note("Schriftglättung der Agentenfenster: eigenes Profil setzt den Shader selbst, bleibt bei Graustufen"),
        Ok(Done::Unchanged) => {}
        Err(e) => note(format!("Schriftglättung der Agentenfenster nicht umgestellt: {e}")),
    }
}
