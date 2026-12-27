//! Tasten vom Laptop wieder zusammensetzen, bevor `tmux` sie liest.
//!
//! Windows schickt Eingaben in Stücken zu 16 Zeichen, und zwischen zwei Stücken kann die Leitung
//! stocken. `tmux` hält eine halbe Folge nach `escape-time` für getippt: im Eingabefeld stand
//! dann `200~…` mitten im Diktat oder `<35;47;12M` von der Maus.

use std::time::Duration;

const ESC: u8 = 0x1b;
/// Eindeutig angefangene Folgen: so lange darf der Rest auf sich warten lassen.
const REST: Duration = Duration::from_secs(5);
/// Könnte auch eine Taste sein (Esc, Alt+[): nicht länger als das zurückhalten.
const MAYBE_KEY: Duration = Duration::from_millis(700);
/// Länger ist keine Antwort eines Terminals; dann ist es keine Folge.
const LONGEST: usize = 4096;

#[derive(Default)]
pub struct Keys {
    held: Vec<u8>,
}

impl Keys {
    /// Was davon jetzt weitergeht; eine angefangene Folge am Ende bleibt hier.
    pub fn push(&mut self, bytes: &[u8]) -> Vec<u8> {
        // Ein einzelnes Esc ist die Taste, auf die Claude sofort hören soll.
        if self.held.is_empty() && bytes == [ESC] {
            return bytes.to_vec();
        }
        self.held.extend_from_slice(bytes);
        let whole = whole_len(&self.held);
        let rest = self.held.split_off(whole);
        std::mem::replace(&mut self.held, rest)
    }

    /// So lange auf den Rest warten; `None` = es fehlt nichts.
    pub fn patience(&self) -> Option<Duration> {
        match self.held.as_slice() {
            [] => None,
            [ESC] | [ESC, _] => Some(MAYBE_KEY),
            _ => Some(REST),
        }
    }

    /// Der Rest kam nicht.
    pub fn give_up(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.held)
    }
}

/// Bis wohin nur ganze Folgen und Zeichen stehen.
fn whole_len(b: &[u8]) -> usize {
    let mut at = 0;
    while at < b.len() {
        match unit_len(&b[at..]) {
            Some(n) => at += n,
            None if b.len() - at > LONGEST => return b.len(),
            None => return at,
        }
    }
    at
}

/// Länge der ersten Folge oder des ersten Zeichens; `None` = noch nicht ganz da.
fn unit_len(b: &[u8]) -> Option<usize> {
    match b {
        [ESC] => None,
        [ESC, b'[', rest @ ..] => {
            let end = rest.iter().position(|c| !(0x20..=0x3f).contains(c))?;
            // Kein Schlusszeichen: die Folge ist kaputt, das nächste Zeichen gehört nicht dazu.
            Some(2 + end + usize::from((0x40..=0x7e).contains(&rest[end])))
        }
        [ESC, b'O', rest @ ..] => rest.first().map(|_| 3),
        [ESC, b']' | b'P' | b'_', rest @ ..] => {
            let end = rest.iter().position(|c| *c == 0x07 || *c == ESC)?;
            match (rest[end], rest.get(end + 1)) {
                (0x07, _) => Some(3 + end),
                (_, None) => None,
                (_, Some(b'\\')) => Some(4 + end),
                _ => Some(2 + end),
            }
        }
        // Alt+Taste: das Zeichen danach kann selbst aus mehreren Bytes bestehen.
        [ESC, rest @ ..] if rest[0] != ESC => char_len(rest).map(|n| 1 + n),
        [ESC, ..] => Some(1),
        _ => char_len(b),
    }
}

fn char_len(b: &[u8]) -> Option<usize> {
    let want = match b[0] {
        0xc2..=0xdf => 2,
        0xe0..=0xef => 3,
        0xf0..=0xf4 => 4,
        _ => 1,
    };
    let have = 1 + b[1..].iter().take(want - 1).take_while(|c| (0x80..=0xbf).contains(*c)).count();
    if have < want && have == b.len() { None } else { Some(have) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DICTATION: &str = "\x1b[200~Größe prüfen 🙂\x1b[201~";

    #[test]
    fn wherever_the_line_stalls_no_piece_ends_inside_a_sequence_or_letter() {
        let answers = "\x1b[?61;4;6;7;14c\x1b[>0;10;1c\x1b]11;rgb:1/2/3\x07\x1b]10;x\x1b\\\x1bP>|WT\x1b\\\x1b[<35;47;32M\x1bOA\x1bä";
        let all = format!("ab{DICTATION}{answers}c");
        let ends: Vec<usize> = {
            let mut k = whole_ends(all.as_bytes());
            k.push(0);
            k
        };
        for cut in 1..all.len() {
            let mut k = Keys::default();
            let first = k.push(&all.as_bytes()[..cut]);
            assert!(ends.contains(&first.len()), "nach {cut} Bytes ging {first:?} weiter");
            let second = k.push(&all.as_bytes()[cut..]);
            assert_eq!([first, second].concat(), all.as_bytes());
            assert_eq!(k.patience(), None);
        }
    }

    fn whole_ends(b: &[u8]) -> Vec<usize> {
        let (mut at, mut ends) = (0, vec![]);
        while let Some(n) = b.get(at..).filter(|r| !r.is_empty()).and_then(unit_len) {
            at += n;
            ends.push(at);
        }
        ends
    }

    #[test]
    fn the_escape_key_is_never_held_back() {
        let mut k = Keys::default();
        assert_eq!(k.push(b"\x1b"), b"\x1b");
        assert_eq!(k.patience(), None);
        assert_eq!(k.push(b"\x1b\x1b"), b"\x1b", "das zweite kann der Anfang einer Folge sein");
        assert_eq!(k.patience(), Some(MAYBE_KEY));
        assert_eq!(k.give_up(), b"\x1b");
    }

    #[test]
    fn a_started_sequence_waits_longer_than_something_that_may_be_a_key() {
        let mut k = Keys::default();
        assert_eq!(k.push(b"x\x1b["), b"x");
        assert_eq!(k.patience(), Some(MAYBE_KEY));
        assert_eq!(k.push(b"20"), b"");
        assert_eq!(k.patience(), Some(REST));
        assert_eq!(k.push(b"0~hallo"), b"\x1b[200~hallo");
    }

    #[test]
    fn broken_input_goes_through_instead_of_blocking_the_keyboard() {
        let mut k = Keys::default();
        assert_eq!(k.push(b"\x1b[12\x03"), b"\x1b[12\x03");
        assert_eq!(k.push(b"\xff\x80a\xc3b"), b"\xff\x80a\xc3b");
        let endless = [b"\x1b]".as_slice(), &[b'x'; LONGEST]].concat();
        assert_eq!(k.push(&endless), endless);
    }
}
