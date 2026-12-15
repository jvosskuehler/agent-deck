//! Prozesse, die aus dem Fenster eines Agenten gestartet wurden (Dev-Server, `dotnet run`,
//! `vitest --watch`, Hintergrundjobs aus Claudes Bash-Werkzeug) und weiterlaufen, nachdem
//! Fenster und Agent zu sind. Das Deck beendet sie von selbst.
//!
//! Hier steht nur die Rechnung, ohne Win32: der Merker ([`tracker`]), was nie beendet
//! wird ([`rules`]), was wann beendet wird ([`targets`]), und die Herkunftsmarke in der
//! Umgebung ([`marker`]). Den
//! Schnappschuss, das Warten und das Beenden macht `deck_services::orphans`.

pub mod marker;
pub mod model;
pub mod targets;
pub mod rules;
pub mod tracker;

pub use marker::{MARKER_VAR, marker_in_env, marker_value, marks_shell, parse_marker};
pub use model::{Key, ORPHANS_FILE, ProcDetails, ProcRow, Saved, ShellId, ShellRecord, Tracked};
pub use targets::{END_AFTER_S, abandoned, kill_order, roots};
pub use rules::{Protected, protected};
pub use tracker::Tracker;
