//! Agenten auf einem Linux-Server: was der Laptop dafür tut (`deck_core::remote`).
//!
//! * [`sign_in`]: Anmeldungen auf dem Server über den Browser des Laptops.
//! * [`ssh`]: das `ssh` von Windows, hinter einem Trait; Tests öffnen nie eine Verbindung.
//! * [`bundle`]: die Programme für den Server, kopiert mit `tar` über ssh.
//! * [`costs`]: Verbrauch der Sitzungen dort für die Kostenansicht.
//! * [`hub`]: Sitzungen, Slots und Stand der Verbindung; ein Thread hält sie offen.
//! * [`known`]: Vorschläge für den Server aus `~/.ssh/config`.
//! * [`mirror`]: schreibt, was der Server meldet, in Zustandsordner und Spiegel.
//! * [`moving`]: einen laufenden Chat mit Gespräch und Arbeitsstand hinbringen.
//! * [`setup`]: Prüfung des Servers und seiner Ordner.
//! * [`sync`]: gleiche Regeln, Erinnerungen und Projekte auf beiden Seiten.

pub mod bundle;
pub mod costs;
pub mod hub;
pub mod known;
pub mod mirror;
pub mod moving;
pub mod setup;
pub mod sign_in;
pub mod ssh;
pub mod sync;
