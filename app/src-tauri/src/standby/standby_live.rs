//! Standby-Ablage: die Zeilen „Was läuft“ einer Karte, ohne Zutun des Agenten.
//!
//! Alle zehn Sekunden liest ein eigener Thread das Ende des Transcripts jedes geparkten
//! Agenten und rechnet daraus, was dort noch im Hintergrund läuft
//! (`deck_core::standby_live`). Ins Protokoll kommen nur Slot und Anzahlen, nie Texte
//! oder Pfade aus dem Transcript.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use deck_core::standby_live::{self, Live};
use deck_core::paths::{load_json, progress_path};
use deck_core::standby_progress;
use deck_core::standby_view::{StandbyBar, StandbyPlan};
use tauri::AppHandle;

use crate::applog::note;
use crate::standby::StandbyCtl;
use crate::state::{lock, shared};

const EVERY: Duration = Duration::from_secs(10);
/// So viel vom Ende des Transcripts wird gelesen. Was davor begann und noch läuft, fehlt.
const TAIL_BYTES: u64 = 1_500_000;

/// Das Ende einer Datei als Text, höchstens `max` Bytes. Beginnt das Stück mitten in der
/// Datei, fällt seine erste, angeschnittene Zeile weg.
pub fn tail(path: &Path, max: u64) -> Option<String> {
    let mut f = File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let start = len.saturating_sub(max);
    let mut buf = Vec::new();
    f.seek(SeekFrom::Start(start)).ok()?;
    f.read_to_end(&mut buf).ok()?;
    let whole = if start == 0 { &buf[..] } else { buf.iter().position(|b| *b == b'\n').map_or(&[][..], |i| &buf[i + 1..]) };
    Some(String::from_utf8_lossy(whole).into_owned())
}

fn modified(path: &str) -> Option<f64> {
    let at = std::fs::metadata(path).ok()?.modified().ok()?;
    at.duration_since(UNIX_EPOCH).ok().map(|d| d.as_secs_f64())
}

/// Was laut diesem Transcript noch läuft; ohne lesbare Datei nichts.
pub fn live_of(transcript: Option<&Path>) -> Live {
    transcript.and_then(|p| tail(p, TAIL_BYTES)).map(|text| standby_live::scan(text.lines())).unwrap_or_default()
}

/// Die Zeilen eines Slots ablegen. Kennt die Ablage ihn noch nicht (erster Takt des Decks
/// steht aus), entsteht kein Eintrag: sonst hätte er einen Zustand, den niemand gemeldet hat.
pub fn set_bars(ctl: &mut StandbyCtl, slot: &str, bars: Vec<StandbyBar>) {
    if let Some(info) = ctl.info.get_mut(slot) {
        info.bars = bars;
    }
}

/// Slot, Balken und Plan eines weggelegten Agenten.
type Found = (String, Vec<StandbyBar>, Option<(StandbyPlan, u8)>);

/// Ein Durchgang. `seen` merkt je Slot die zuletzt gemeldeten Anzahlen (Befehle, Agenten).
fn tick(app: &AppHandle, seen: &mut BTreeMap<String, (usize, usize)>) {
    let s = shared(app);
    let (parked, english) = {
        let c = lock(&s.standby);
        (if c.enabled { c.parked.all() } else { Default::default() }, c.english)
    };
    seen.retain(|slot, _| parked.contains(slot));
    if parked.is_empty() {
        return;
    }
    let (state_dir, transcripts): (PathBuf, Vec<(String, Option<PathBuf>)>) = {
        let deck = lock(&s.deck);
        let list = parked.iter().map(|slot| (slot.clone(), deck.state_of(slot).and_then(|st| st.get("transcript")).and_then(|v| v.as_str()).map(PathBuf::from))).collect();
        (deck.paths.state_dir.clone(), list)
    };
    // Gelesen wird ohne Sperre: ein großes Transcript soll weder Deck noch Zeiger aufhalten.
    let now = crate::now();
    let found: Vec<Found> = transcripts
        .into_iter()
        .map(|(slot, path)| {
            let live = live_of(path.as_deref());
            let counts = (live.shells.len(), live.agents.len());
            let before = seen.insert(slot.clone(), counts);
            if before != Some(counts) && (before.is_some() || counts != (0, 0)) {
                note(format!("Ablage: bei {slot} laufen {} Befehle und {} Unteragenten", counts.0, counts.1));
            }
            // Angesagte Schritte des Agenten (`deck-report progress`), wenn es welche gibt.
            let plan = load_json(&progress_path(&state_dir, &slot)).as_ref().and_then(standby_progress::parse).map(|p| standby_progress::view(&p, now, english));
            (slot, standby_live::bars(&live, now, &modified, english), plan)
        })
        .collect();
    let mut c = lock(&s.standby);
    for (slot, bars, plan) in found {
        set_bars(&mut c, &slot, bars);
        if let Some(info) = c.info.get_mut(&slot) {
            info.progress = plan.as_ref().map(|(_, pct)| *pct);
            info.plan = plan.map(|(p, _)| p);
        }
    }
}

/// Den Thread starten. Er läuft immer, tut aber nur etwas, solange die Ablage an ist und
/// etwas in ihr liegt.
pub fn start(app: &AppHandle) {
    let app = app.clone();
    std::thread::Builder::new()
        .name("standby-live".into())
        .spawn(move || {
            let mut seen = BTreeMap::new();
            loop {
                std::thread::sleep(EVERY);
                tick(&app, &mut seen);
            }
        })
        .ok();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_partial_line_of_the_tail_is_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("t.jsonl");
        std::fs::write(&file, "erste Zeile\nzweite Zeile\ndritte\n").unwrap();
        assert_eq!(tail(&file, 22).as_deref(), Some("zweite Zeile\ndritte\n"), "Schnitt mitten in der ersten Zeile");
        assert_eq!(tail(&file, 10).as_deref(), Some("dritte\n"));
        assert_eq!(tail(&file, 4).as_deref(), Some(""), "nur ein Rest ohne Zeilenanfang");
    }

    #[test]
    fn a_file_that_fits_is_read_from_its_first_line() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("t.jsonl");
        std::fs::write(&file, "erste Zeile\nzweite").unwrap();
        assert_eq!(tail(&file, 1000).as_deref(), Some("erste Zeile\nzweite"));
        assert_eq!(tail(&dir.path().join("fehlt.jsonl"), 1000), None);
    }

    #[test]
    fn a_running_command_in_the_transcript_becomes_a_line_of_the_card() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("t.jsonl");
        let lines = [
            serde_json::json!({"type": "assistant", "timestamp": "2026-03-02T10:00:00Z", "message": {"content": [
                {"type": "tool_use", "id": "toolu_1", "name": "Bash", "input": {"command": "make", "description": "Tests laufen lassen", "run_in_background": true}}]}}),
            serde_json::json!({"type": "user", "timestamp": "2026-03-02T10:00:01Z", "toolUseResult": {"backgroundTaskId": "b1"}, "message": {"content": [
                {"type": "tool_result", "tool_use_id": "toolu_1", "content": "Command running in background with ID: b1."}]}}),
        ];
        std::fs::write(&file, lines.iter().map(|l| format!("{l}\n")).collect::<String>()).unwrap();
        let live = live_of(Some(&file));
        let bars = standby_live::bars(&live, 0.0, &modified, false);
        assert_eq!((bars.len(), bars[0].label.as_str(), bars[0].kind.as_str()), (1, "Tests laufen lassen", "wait"));
        assert_eq!(live_of(None), Live::default());
        assert_eq!(live_of(Some(&dir.path().join("fehlt.jsonl"))), Live::default());
    }
}
