//! Das Gedächtnis des Kostendienstes auf der Platte (`CostLedger::save`): laden beim ersten
//! Lauf, speichern höchstens alle zehn Minuten.

use deck_core::paths::atomic_write;

use super::*;

/// So oft wird das Gedächtnis gespeichert; was danach kam, liest der nächste Start nach.
const SAVE_EVERY_S: f64 = 600.0;
/// Danach fängt ein Start einmal von vorn an: Einträge zu längst gelöschten Transcripts
/// blieben sonst für immer in der Datei.
const RENEW_S: f64 = 30.0 * 86_400.0;

impl CostScanner {
    /// Gedächtnis und Lesestellen, für [`CostScanner::load`].
    pub fn save(&self, prefix: &str) -> Vec<u8> {
        let offsets = self.offsets.iter().filter_map(|(p, n)| Some((p.to_str()?.to_string(), *n))).collect();
        self.ledger.save(prefix, offsets)
    }

    /// Dort weitermachen, wo ein früheres Deck aufhörte. `false` = nichts Brauchbares.
    pub fn load(&mut self, bytes: &[u8], prefix: &str, now: f64) -> bool {
        let Some((ledger, offsets)) = CostLedger::load(bytes, prefix, self.rules) else { return false };
        if now - ledger.born > RENEW_S {
            return false;
        }
        self.ledger = ledger;
        self.offsets = offsets.into_iter().map(|(p, n)| (PathBuf::from(p), n)).collect();
        true
    }
}

/// Wo das Gedächtnis zwischen zwei Starts liegt ([`CostScanner::save`]).
#[derive(Default)]
pub(super) struct Cache {
    file: Option<PathBuf>,
    /// Zuletzt gespeichert oder geladen (Unix-Sekunden).
    at: f64,
    tried: bool,
}

impl Cache {
    pub(super) fn at(file: Option<PathBuf>) -> Cache {
        Cache { file, ..Cache::default() }
    }

    /// Einmal je Dienst, vor dem ersten Lauf.
    pub(super) fn load(&mut self, scanner: &mut CostScanner, now: f64, prefix: &str) {
        if std::mem::replace(&mut self.tried, true) {
            return;
        }
        let bytes = self.file.as_ref().and_then(|f| fs::read(f).ok());
        if bytes.is_some_and(|b| scanner.load(&b, prefix, now)) {
            self.at = now;
        }
    }

    pub(super) fn save(&mut self, scanner: &mut CostScanner, now: f64, prefix: &str) -> io::Result<()> {
        let Some(file) = self.file.as_ref().filter(|_| now - self.at >= SAVE_EVERY_S) else { return Ok(()) };
        self.at = now;
        if scanner.ledger.born == 0.0 {
            scanner.ledger.born = now;
        }
        atomic_write(file, &scanner.save(prefix))
    }
}
