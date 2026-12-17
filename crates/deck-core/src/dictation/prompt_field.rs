//! Claudes Eingabefeld im Terminal: der Text vor und hinter dem Cursor. Connect nimmt
//! keinen Cursor-Kontext an, darum liest das Deck ihn selbst vom Bildschirm ab.
//!
//! Das Feld liegt zwischen zwei waagerechten Linien, die erste Zeile beginnt mit `❯ `,
//! Folgezeilen sind um zwei Zellen eingerückt. Der Cursor der Konsole steht darin.

use serde::{Deserialize, Serialize};

/// Sichtbarer Bildschirm einer Konsole; Zeilen und Cursor zählen ab oben links.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Screen {
    pub rows: Vec<String>,
    pub cursor_x: usize,
    pub cursor_y: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CursorContext {
    pub before: String,
    pub after: String,
}

/// Breite des Vorspanns (`❯ ` bzw. Einrückung).
const INDENT: usize = 2;

const MARKS: [char; 3] = ['❯', '>', '!'];

fn is_rule(row: &str) -> bool {
    row.starts_with("──────────")
}

fn cells(row: &str, from: usize, to: usize) -> String {
    row.chars().skip(from).take(to.saturating_sub(from)).collect()
}

/// `None`: gerade ist kein Eingabefeld da (Rückfrage, Menü, kein Claude).
pub fn read(screen: &Screen) -> Option<CursorContext> {
    let (x, y) = (screen.cursor_x, screen.cursor_y);
    let rows = &screen.rows;
    if y >= rows.len() || is_rule(&rows[y]) {
        return None;
    }
    let top = rows[..y].iter().rposition(|r| is_rule(r))?;
    let bottom = y + rows[y..].iter().position(|r| is_rule(r))?;
    let first = top + 1;
    if !rows[first].starts_with(MARKS) {
        return None;
    }
    let mut before: Vec<String> = rows[first..y].iter().map(|r| cells(r, INDENT, usize::MAX).trim_end().to_string()).collect();
    before.push(cells(&rows[y], INDENT, x));
    let mut after = vec![cells(&rows[y], x.max(INDENT), usize::MAX).trim_end().to_string()];
    after.extend(rows[y + 1..bottom].iter().map(|r| cells(r, INDENT, usize::MAX).trim_end().to_string()));
    let before = before.join("\n");
    // Im leeren Feld steht hinter dem Cursor nur Claudes grauer Vorschlag.
    let after = if before.is_empty() { String::new() } else { after.join("\n").trim_end().to_string() };
    Some(CursorContext { before, after })
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULE: &str = "───────────────────────────────";

    fn screen(field: &[&str], x: usize, line: usize) -> Screen {
        let mut rows = vec!["● Fertig.".to_string(), String::new(), RULE.to_string()];
        rows.extend(field.iter().map(|s| s.to_string()));
        rows.push(RULE.into());
        rows.push("  B48 · Titel".into());
        Screen { rows, cursor_x: x, cursor_y: 3 + line }
    }

    fn context(before: &str, after: &str) -> Option<CursorContext> {
        Some(CursorContext { before: before.into(), after: after.into() })
    }

    #[test]
    fn an_empty_field_has_no_context_even_with_a_suggestion_in_it() {
        assert_eq!(read(&screen(&["❯ "], 2, 0)), context("", ""));
        assert_eq!(read(&screen(&["❯ Try \"fix the tests\""], 2, 0)), context("", ""));
    }

    #[test]
    fn the_text_is_split_at_the_cursor() {
        assert_eq!(read(&screen(&["❯ Bitte prüfe das"], 8, 0)), context("Bitte ", "prüfe das"));
        assert_eq!(read(&screen(&["❯ Bitte prüfe "], 14, 0)), context("Bitte prüfe ", ""));
    }

    #[test]
    fn further_lines_lose_their_indent() {
        let s = screen(&["❯ Erste Zeile", "  zweite Zeile", "  dritte"], 9, 1);
        assert_eq!(read(&s), context("Erste Zeile\nzweite ", "Zeile\ndritte"));
    }

    #[test]
    fn a_rule_with_a_title_in_it_still_frames_the_field() {
        let mut s = screen(&["❯ Hallo"], 7, 0);
        s.rows[2] = "─────────────── Mein Titel ──".into();
        assert_eq!(read(&s), context("Hallo", ""));
    }

    #[test]
    fn without_a_prompt_field_there_is_nothing_to_dictate_into() {
        assert_eq!(read(&screen(&["  1. Ja", "❯ 2. Nein"], 0, 1)), None);
        assert_eq!(read(&Screen { rows: vec!["PS C:\\> ".into()], cursor_x: 8, cursor_y: 0 }), None);
        assert_eq!(read(&Screen::default()), None);
    }
}
