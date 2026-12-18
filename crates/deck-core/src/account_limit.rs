//! Wann das Deck den Standard von selbst auf ein anderes Konto setzt.
//!
//! Ist das Standardkonto fällig (`account_choice::Standing::due`, kurz vor voll) und hat ein
//! anderes Luft (`account_choice::target`), setzt das Deck den Standard dorthin, einmal je
//! fälligem Konto ([`AutoMemo`]): wer danach von Hand zurückstellt, bleibt dort, bis das
//! Konto wieder Luft hatte.

use std::collections::BTreeSet;

/// Welche Konten das Deck schon einmal von selbst verlassen hat, seit sie fällig sind.
#[derive(Debug, Clone, Default)]
pub struct AutoMemo {
    left: BTreeSet<String>,
}

impl AutoMemo {
    /// Soll das Deck jetzt von `default` auf `target` wechseln? Nur, wenn `default` fällig
    /// ist (`due`), es ein Ziel gibt und das Deck dieses Konto nicht schon einmal verlassen
    /// hat. Ein Konto, das nicht mehr fällig ist, gilt wieder als unverbraucht. `Some(ziel)`
    /// vermerkt den Wechsel gleich.
    pub fn switch<'a>(&mut self, default: &str, due: &[&str], target: Option<&'a str>) -> Option<&'a str> {
        self.left.retain(|id| due.contains(&id.as_str()));
        if !due.contains(&default) || self.left.contains(default) {
            return None;
        }
        let to = target?;
        self.left.insert(default.to_string());
        Some(to)
    }
}
