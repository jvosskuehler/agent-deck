//! Arbeiter ohne Fenster: ein eigener `claude -p`-Prozess je Arbeitsstrang, bewacht von
//! einem losgelösten Aufseher (`deck-worker`, Wirkung in `deck_workers`).
//!
//! Claude Code liest die Anmeldung bei jeder Anfrage neu aus seinem `CLAUDE_CONFIG_DIR`.
//! Zeigt der auf eine Verknüpfung (`slots\<name>`), wechselt der Aufseher das Konto, indem
//! er sie umhängt: ohne Neustart, Unteragenten wechseln mit, der Cache bleibt. In
//! Sitzungen mit Fenster sperrt Claude Code das; darum gibt es den Weg nur für `-p`.
//!
//! Hier steht nur die Rechnung: Ereignisse lesen ([`event`]), Stand der Runde
//! ([`progress`]), Regeln für Wechsel, Neustart und Warten ([`rules`]), Grenzen ([`limits`]),
//! Reihenfolge und Kontenwahl über alle Arbeiter ([`admission`]), Zustandsdatei
//! ([`record`]), Tätigkeit ([`doing`]) und Befehlszeile ([`args`]).

pub mod admission;
pub mod args;
pub mod doing;
pub mod event;
pub mod limits;
pub mod progress;
pub mod record;
pub mod rules;

/// Ordner der Mod für die Zeile unter der Eingabe, neben den Programmen bzw. im App-Ordner.
pub const LINE_MOD: &str = "mod/arbeiter-zeile";
