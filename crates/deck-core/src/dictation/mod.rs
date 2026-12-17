//! Diktieren mit ORPHEUS in den Agenten, der vorn ist: Sprechtaste tippen, sprechen,
//! nochmal tippen. Der Text landet am Cursor, abgeschickt wird von Hand.
//!
//! | Modul | Was |
//! |---|---|
//! | [`trigger`] | aus Tasten wird Start, Ende oder Abbruch |
//! | [`talk_key`] | welche Taste die Sprechtaste ist (Vorgabe Strg rechts) |
//! | [`audio`] | Pegel, Abschnitte an Sprechpausen, WAV |
//! | [`prompt_field`] | Claudes Eingabefeld aus dem Bildschirminhalt lesen |
//! | [`seam`] | der diktierte Text passend zum Text um den Cursor |
//! | [`paste`] | der Text als Eingabe fürs Terminal |
//! | [`polish`] | Auftrag an Claude und Prüfung der Antwort |

pub mod audio;
pub mod paste;
pub mod polish;
pub mod prompt_field;
pub mod seam;
pub mod talk_key;
pub mod trigger;
