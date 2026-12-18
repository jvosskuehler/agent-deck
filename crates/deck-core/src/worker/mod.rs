//! Arbeiter ohne Fenster: ein eigener `claude -p`-Prozess je Arbeitsstrang, bewacht von
//! einem losgelösten Aufseher (`deck-worker`, Wirkung in `deck_services::worker`).
//!
//! Claude Code liest die Anmeldung bei jeder Anfrage neu aus seinem `CLAUDE_CONFIG_DIR`.
//! Zeigt der auf eine Junction (`slots\<name>`), wechselt der Aufseher das Konto, indem
//! er sie umhängt: ohne Neustart, Unteragenten wechseln mit, der Cache bleibt. In
//! Sitzungen mit Fenster sperrt Claude Code das; darum gibt es den Weg nur für `-p`.
//!
//! Hier steht nur die Rechnung: Ereignisse lesen ([`event`]), Stand der Runde
//! ([`progress`]), Regeln für Wechsel, Neustart und Warten ([`rules`]), Zustandsdatei
//! ([`record`]) und Befehlszeile ([`args`]).

pub mod args;
pub mod event;
pub mod progress;
pub mod record;
pub mod rules;
