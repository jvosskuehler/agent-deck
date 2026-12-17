//! Die Nahtstelle: der diktierte Text passend zu dem, was um den Cursor steht. Nur
//! Sicheres per Regel: Leerzeichen, Großschreibung nach Satzende, Kleinschreibung bei
//! Wörtern, die nie Nomen sind, und der Schlusspunkt mitten im Satz.

use super::prompt_field::CursorContext;

/// Wörter, die mitten im Satz immer klein sind. „Sie“, „Ihr“ und alles, was auch ein Nomen
/// sein kann, fehlt mit Absicht.
const ALWAYS_LOWER: &[&str] = &[
    "aber", "als", "also", "am", "an", "auch", "auf", "aus", "bei", "bis", "bitte", "da", "damit", "dann", "das", "dass", "dem",
    "den", "denn", "der", "des", "die", "dies", "diese", "diesem", "diesen", "dieser", "dieses", "doch", "du", "durch", "ein",
    "eine", "einem", "einen", "einer", "es", "falls", "für", "gegen", "hat", "ich", "im", "in", "ist", "ja", "jetzt", "kann",
    "mit", "nach", "nicht", "noch", "nur", "ob", "oder", "ohne", "sind", "so", "sondern", "soll", "sowie", "statt", "über", "um",
    "und", "unter", "vom", "von", "vor", "war", "was", "weil", "wenn", "wie", "wir", "wird", "wo", "zu", "zum", "zur", "and",
    "or", "but", "the", "with", "for", "to", "of",
];

fn ends_sentence(c: char) -> bool {
    matches!(c, '.' | '!' | '?' | '…' | ':' | '\n')
}

fn recase(text: &str, upper: bool) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(c) if upper => c.to_uppercase().chain(chars).collect(),
        Some(c) => c.to_lowercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// Der einzufügende Text samt Leerzeichen an den Rändern; leer bleibt leer.
pub fn join(dictated: &str, ctx: &CursorContext) -> String {
    let mut text = dictated.trim().to_string();
    if text.is_empty() {
        return text;
    }
    let last = ctx.before.chars().last();
    let last_word = ctx.before.trim_end().chars().last();
    let goes_on = ctx.after.chars().find(|c| !c.is_whitespace()).is_some_and(|c| c.is_lowercase() || c == ',');

    if last_word.is_none_or(ends_sentence) {
        text = recase(&text, true);
    } else {
        let first: String = text.chars().take_while(|c| c.is_alphabetic()).collect();
        if ALWAYS_LOWER.contains(&first.to_lowercase().as_str()) {
            text = recase(&text, false);
        }
    }
    if goes_on && text.ends_with('.') && !text.ends_with("..") {
        text.pop();
    }
    if last.is_some_and(|c| !c.is_whitespace() && !matches!(c, '(' | '[' | '{' | '„' | '"' | '/' | '@' | '`' | '-')) {
        text.insert(0, ' ');
    }
    if ctx.after.chars().next().is_some_and(|c| c.is_alphanumeric()) {
        text.push(' ');
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(before: &str, after: &str, dictated: &str) -> String {
        join(dictated, &CursorContext { before: before.into(), after: after.into() })
    }

    #[test]
    fn into_an_empty_field_goes_the_text_as_it_is() {
        assert_eq!(at("", "", " Bitte prüfe den Build. "), "Bitte prüfe den Build.");
        assert_eq!(at("", "", "bitte prüfe"), "Bitte prüfe");
        assert_eq!(at("Hallo", "", "  "), "");
    }

    #[test]
    fn after_a_sentence_a_space_and_a_capital_follow() {
        assert_eq!(at("Das war gut.", "", "und jetzt weiter."), " Und jetzt weiter.");
        assert_eq!(at("Das war gut. ", "", "Und jetzt."), "Und jetzt.");
    }

    #[test]
    fn inside_a_sentence_only_words_that_are_never_nouns_turn_lower_case() {
        assert_eq!(at("Prüfe den Build", "", "Und danach die Tests."), " und danach die Tests.");
        assert_eq!(at("Prüfe den ", "", "Build von gestern."), "Build von gestern.");
        assert_eq!(at("Frag bitte ", "", "Sie oder mich."), "Sie oder mich.");
    }

    #[test]
    fn dictating_into_the_middle_keeps_the_sentence_running() {
        assert_eq!(at("Prüfe ", "und melde dich", "Den Build."), "den Build ");
        assert_eq!(at("Prüfe", ", dann melde dich", "Den Build."), " den Build");
        assert_eq!(at("Erster Satz. ", "Dritter Satz.", "Zweiter Satz."), "Zweiter Satz. ");
    }

    #[test]
    fn no_space_after_an_opening_bracket_or_a_path() {
        assert_eq!(at("siehe (", ")", "Den Anhang"), "den Anhang");
        assert_eq!(at("Datei src/", "", "Main"), "Main");
    }
}
