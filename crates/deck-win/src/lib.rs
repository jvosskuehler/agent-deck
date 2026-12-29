//! Die Win32-Schicht des Agent Deck: Fenster finden, fokussieren und anordnen, Monitore
//! und DPI, Prozesse, Tasten in fremde Konsolen, globale Tastenkürzel und DPAPI. Portiert aus `deck/platform/` der Python-Fassung.
//!
//! Für die App gilt: was nach außen wirkt, ruft sie über die Traits in [`effects`] auf,
//! damit Tests Attrappen bekommen. Zusätzlich sperrt [`forbid_effects`] alle echten
//! Eingriffe prozessweit; in den Unit-Tests dieser Crate sind sie immer gesperrt.
//!
//! Koordinaten sind echte Bildschirmpixel (Per-Monitor-V2, siehe [`dpi`]), Rechtecke
//! immer (links, oben, rechts, unten), siehe [`Rect`].
//!
//! Nicht portiert, weil es nur für tkinter nötig war: Per-Pixel-Alpha für das
//! Griff-Fenster (`layered.py`; der Griff ist jetzt WebView), Timer-Auflösung
//! (`timing.py`), Fensterbeschnitt (`clip.py`), der Tk-Oberflächenfaktor in `dpi.py`.
//! Ebenso der UI-Automation-Rückfall `wt_uia.py`: jeder Agent hat heute ein eigenes
//! Windows-Terminal-Fenster.

#![cfg(windows)]

pub mod arrange;
pub mod clipboard;
pub mod console_input;
pub mod console_screen;
pub mod dpapi;
pub mod dpi;
pub mod effects;
pub mod focus;
pub mod folder_pick;
pub mod foreground_watch;
pub mod frame_window;
pub mod glide;
pub mod hidden;
pub mod hotkey;
pub mod key_hook;
pub mod key_watch;
pub mod idle;
pub mod junction;
pub mod menu_height;
pub mod mic;
pub mod monitor;
pub mod mouse_hook;
pub mod proc_env;
pub mod proc_scan;
pub mod procs;
pub mod region;
pub mod session;
pub mod shadow_window;
pub mod taskbar;
pub mod theme;
pub mod thread_priority;
pub mod thumbs;
pub mod time_zone;
pub mod tcp_listen;
pub mod together;
pub mod typed;
pub mod veil;
pub mod wheel_cover;
pub mod which;
pub mod window;
pub mod window_name;

mod guard;
mod thumbs_motion;
mod thumbs_window;
mod types;

pub use guard::{effects_forbidden, forbid_effects};
pub use types::{Error, Hwnd, Rect, Result};
pub use window::{WT_WINDOW_CLASS, WindowInfo};
