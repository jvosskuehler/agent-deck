//! Der Text als Eingabe fürs Terminal: je Stück ein Bracketed Paste, damit ein
//! Zeilenumbruch nichts abschickt. Kurze Stücke, weil Claude Code einen langen oder
//! mehrzeiligen Paste zu „[Pasted text …]“ zusammenfaltet und man ihn dann nicht mehr liest.

const START: &str = "\x1b[200~";
const END: &str = "\x1b[201~";

/// Längstes Stück in Zeichen.
const PIECE: usize = 300;

/// Steuerzeichen raus: ein ESC im Text könnte den Paste vorzeitig beenden.
fn clean(text: &str) -> String {
    text.replace("\r\n", "\n").chars().filter(|c| *c == '\n' || !c.is_control()).collect()
}

/// Die Folgen, die nacheinander in die Konsole gehen.
pub fn sequences(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in clean(text).split_inclusive('\n') {
        let mut rest: Vec<char> = line.chars().collect();
        while !rest.is_empty() {
            let tail = rest.split_off(rest.len().min(PIECE));
            out.push(format!("{START}{}{END}", rest.iter().collect::<String>()));
            rest = tail;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(text: &str) -> String {
        sequences(text).iter().map(|s| s.strip_prefix(START).unwrap().strip_suffix(END).unwrap().to_string()).collect()
    }

    #[test]
    fn nothing_is_lost_and_every_piece_is_short_and_has_at_most_one_line_break() {
        let text = format!("{}\nzweite Zeile mit ä\n\nEnde", "wort ".repeat(200));
        assert_eq!(plain(&text), text);
        for s in sequences(&text) {
            assert!(s.chars().count() <= PIECE + START.len() + END.len());
            assert!(s.matches('\n').count() <= 1);
        }
    }

    #[test]
    fn control_characters_cannot_break_out_of_the_paste() {
        assert_eq!(plain("a\x1b[201~\rb\x03"), "a[201~b");
        assert_eq!(plain("a\r\nb"), "a\nb");
        assert!(sequences("").is_empty());
    }
}
