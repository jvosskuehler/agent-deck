//! Chats auf dem Laptop und auf dem Server schreiben einander (`deck-chat`), gleich unter
//! welchem Konto sie laufen. Was Claude Code selbst dafür hat, endet an der Kontogrenze.
//!
//! * [`roster`]: welche Chats auf diesem Rechner laufen und wie man sie erreicht.
//! * [`letter`]: eine Nachricht und die Zeile, die Claude Code in seinem Postfach erwartet.
//! * [`post`]: Ausgang, Bestätigungen und die Liste der anderen Seite, als Dateien.
//! * [`exchange`]: was beide Enden der Verbindung zum Server gleich tun.
//! * [`task`]: ein Arbeiter auf der anderen Seite, und was sie erlaubt.
//! * [`command`], [`order`]: `deck-chat` selbst, mit `worker` in `order`.

pub mod command;
pub mod exchange;
pub mod letter;
pub mod order;
pub mod post;
pub mod roster;
pub mod task;

use serde::{Deserialize, Serialize};

/// Der Befehl in den Chats auf beiden Seiten.
pub const COMMAND: &str = "deck-chat";
/// Unter dem App-Ordner bzw. auf dem Server je Deck.
pub const DIR: &str = "chats";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    Laptop,
    Server,
}

impl Place {
    pub fn other(self) -> Place {
        match self {
            Place::Laptop => Place::Server,
            Place::Server => Place::Laptop,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Place::Laptop => "laptop",
            Place::Server => "server",
        }
    }
}

/// Ein laufender Chat, wie ihn die andere Seite sieht.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chat {
    /// Session-Id; wechselt beim Kontowechsel, der Slot nicht.
    pub id: String,
    #[serde(default)]
    pub slot: Option<String>,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub busy: bool,
}

impl Chat {
    /// Womit man ihn anspricht: der Slot, ohne Fenster der Anfang der Session-Id.
    pub fn address(&self) -> String {
        self.slot.clone().unwrap_or_else(|| self.id.chars().take(8).collect())
    }
}

fn names(all: &[&Chat]) -> String {
    all.iter().map(|c| format!("{} ({})", c.address(), c.title)).collect::<Vec<_>>().join(", ")
}

/// Den Chat zu `word` finden: Slot, Anfang der Session-Id (ab 6 Zeichen) oder ganzer Titel. Ein
/// Stück vom Titel schlägt nur vor: es träfe sonst irgendwann den falschen Chat.
pub fn find<'a>(all: &[&'a Chat], word: &str) -> Result<&'a Chat, String> {
    let w = word.trim();
    let same = |a: &str| a.eq_ignore_ascii_case(w);
    let low = w.to_lowercase();
    type Rule<'r> = Box<dyn Fn(&Chat) -> bool + 'r>;
    let rules: [Rule; 3] = [
        Box::new(|c| c.slot.as_deref().is_some_and(same) || same(&c.id)),
        Box::new(|c| w.len() >= 6 && c.id.get(..w.len()).is_some_and(same)),
        Box::new(|c| c.title.to_lowercase() == low),
    ];
    for fits in rules.iter().filter(|_| !w.is_empty()) {
        let hits: Vec<&Chat> = all.iter().copied().filter(|c| fits(c)).collect();
        match hits.as_slice() {
            [] => {}
            [one] => return Ok(one),
            many => return Err(format!("\"{w}\" fits several chats: {}. Use the address in front.", names(many))),
        }
    }
    let close: Vec<&Chat> = all.iter().copied().filter(|c| !low.is_empty() && c.title.to_lowercase().contains(&low)).collect();
    if !close.is_empty() {
        return Err(format!("No chat is called \"{w}\". Did you mean {}? Use the address in front.", names(&close)));
    }
    Err(format!("No running chat \"{w}\". `{COMMAND} list` shows all of them."))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chat(id: &str, slot: Option<&str>, title: &str) -> Chat {
        Chat { id: id.into(), slot: slot.map(String::from), title: title.into(), busy: false }
    }

    #[test]
    fn a_chat_is_found_by_slot_id_or_title_and_never_guessed() {
        let all = [chat("1a746259-6967", Some("B12"), "Python Refactoring"), chat("1a746259-7000", None, "Python Tests"), chat("ffff0000-1", Some("B1"), "Deck")];
        let all: Vec<&Chat> = all.iter().collect();
        assert_eq!(find(&all, "b12").unwrap().title, "Python Refactoring");
        assert_eq!(find(&all, "B1").unwrap().title, "Deck", "B1 ist nicht der Anfang von B12");
        assert_eq!(find(&all, "ffff00").unwrap().title, "Deck");
        assert_eq!(find(&all, "python tests").unwrap().id, "1a746259-7000");
        assert!(find(&all, "refactor").unwrap_err().contains("Did you mean B12 (Python Refactoring)?"));
        assert!(find(&all, "1a746259").unwrap_err().contains("several"));
        assert!(find(&all, "Python").unwrap_err().contains("1a746259 (Python Tests)"));
        assert!(find(&all, "").is_err() && find(&all, "gibt es nicht").is_err());
    }
}
