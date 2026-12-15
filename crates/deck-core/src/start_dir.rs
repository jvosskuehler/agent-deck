//! Der Ordner, in dem eine Session gestartet wurde.
//!
//! Die Hooks melden als `cwd` das Verzeichnis, in dem Claude gerade arbeitet; wechselt es
//! im Lauf der Arbeit (etwa in einen worktree), wandert der Wert mit. Projektregeln,
//! Projekt-Gedächtnis und der Ort des Transcripts hängen aber am Startordner, und dort soll
//! ein Chat auch wieder aufgehen (Wiederherstellen, Fortsetzen nach Absturz, Kontoumzug).
//!
//! Das Transcript liegt unter `projects\<Ordnername>\<session>.jsonl`, der Ordnername ist
//! der Startordner mit `-` für jedes Zeichen außer Buchstaben und Ziffern (Claude Code).
//! Umkehren lässt sich das nicht, aber prüfen: der Startordner ist einer der bekannten
//! Ordner oder einer ihrer Elternordner, dessen Name passt.

/// Der Startordner. `transcript`: Pfad des Transcripts aus der Zustandsdatei; `launched`:
/// der Ordner, mit dem das Deck das Fenster öffnete; `known`: der bisher gemerkte (Abbild);
/// `reported`: der zuletzt gemeldete. Ohne passendes Transcript (Agenten in WSL, sehr lange
/// Pfade) gilt der erste bekannte in dieser Reihenfolge.
pub fn start_dir(transcript: Option<&str>, launched: Option<&str>, known: Option<&str>, reported: Option<&str>) -> Option<String> {
    let candidates: Vec<&str> = [launched, known, reported].into_iter().flatten().map(str::trim).filter(|p| !p.is_empty()).collect();
    if let Some(project) = transcript.and_then(project_folder) {
        let hit = candidates.iter().copied().flat_map(ancestors).find(|a| mangle(a).eq_ignore_ascii_case(project));
        if let Some(dir) = hit {
            return Some(dir.to_string());
        }
    }
    candidates.first().map(|c| c.to_string())
}

/// Der Name des Projektordners, in dem das Transcript liegt.
fn project_folder(transcript: &str) -> Option<&str> {
    let parent = &transcript[..transcript.rfind(['\\', '/'])?];
    let name = &parent[parent.rfind(['\\', '/']).map_or(0, |i| i + 1)..];
    (!name.is_empty()).then_some(name)
}

/// Der Ordner selbst und seine Elternordner, ohne abschließenden Trenner.
fn ancestors(path: &str) -> impl Iterator<Item = &str> {
    let start = path.trim_end_matches(['\\', '/']);
    std::iter::successors(Some(start).filter(|s| !s.is_empty()), |s| s.rfind(['\\', '/']).map(|i| &s[..i]).filter(|s| !s.is_empty()))
}

fn mangle(dir: &str) -> String {
    dir.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect()
}

#[cfg(test)]
mod tests {
    use super::start_dir;

    const TRANSCRIPT: &str = r"C:\Users\JörgMüßig\.claude\projects\C--Users-J-rgM--ig-Repos\f9cc922b.jsonl";

    #[test]
    fn the_start_folder_is_the_ancestor_of_the_reported_one_whose_name_the_transcript_folder_carries() {
        let wandered = r"C:\Users\JörgMüßig\Repos\wt\playground-deck";
        assert_eq!(start_dir(Some(TRANSCRIPT), None, None, Some(wandered)).as_deref(), Some(r"C:\Users\JörgMüßig\Repos"));
        assert_eq!(
            start_dir(Some(TRANSCRIPT), None, Some(wandered), Some(wandered)).as_deref(),
            Some(r"C:\Users\JörgMüßig\Repos"),
            "auch ein schon gewandertes Abbild wird richtig"
        );
        let lower = r"c:\users\jörgmüßig\repos\wt";
        assert_eq!(start_dir(Some(TRANSCRIPT), None, None, Some(lower)).as_deref(), Some(r"c:\users\jörgmüßig\repos"), "Groß und klein egal");
    }

    #[test]
    fn without_a_matching_transcript_the_launch_folder_wins_then_the_known_then_the_reported() {
        let (launched, known, reported) = (Some(r"C:\A"), Some(r"C:\B"), Some(r"C:\B\wt\x"));
        assert_eq!(start_dir(None, launched, known, reported).as_deref(), Some(r"C:\A"));
        assert_eq!(start_dir(None, None, known, reported).as_deref(), Some(r"C:\B"));
        assert_eq!(start_dir(Some(r"\\wsl.localhost\U\home\u\.claude\projects\-home-u-repo\s.jsonl"), None, None, reported).as_deref(), Some(r"C:\B\wt\x"));
        assert_eq!(start_dir(None, Some("  "), None, None), None);
    }
}
