//! Schriftglättung der Agentenfenster je Thema: dunkel ClearType, hell Graustufen mit Shader.
//!
//! Windows Terminal glättet mit einem Pixel-Shader nur in Graustufen. Den Shader braucht
//! das Deck aber nur im hellen Schema (blasser Text, [`crate::look`]); im dunklen tut er
//! nichts. Darum steht er nur dort im Profil, und dunkel gibt es ClearType.
//!
//! Umgestellt wird in Dateien des Decks, nie in der `settings.json` des Nutzers:
//! - Profil aus dem Fragment des Decks: die beiden Schlüssel dort.
//! - Eigenes Profil des Nutzers: ein Zusatz-Fragment, das dieses Profil ergänzt
//!   (`updates`). Setzt das eigene Profil den Shader selbst, gewinnt es; dann bleibt es
//!   bei Graustufen ([`Plan::Blocked`]).
//!
//! Windows Terminal liest Fragmente nur zusammen mit seinen Einstellungen neu. Darum
//! bekommt die `settings.json` nach einer Änderung einen neuen Zeitstempel, ihr Inhalt
//! bleibt.

use std::path::{Path, PathBuf};

use deck_core::wt::PROFILE;
use serde_json::{Map, Value, json};

use crate::guard;
use crate::wt_fragment::{SOURCE, fragment_path};

pub const FILE: &str = "agent-deck-sharp.json";
const SHADER_KEY: &str = "experimental.pixelShaderPath";
const SMOOTHING_KEY: &str = "antialiasingMode";

/// `%LOCALAPPDATA%\Microsoft\Windows Terminal\Fragments\AgentDeck\agent-deck-sharp.json`.
pub fn sharp_path() -> PathBuf {
    fragment_path().with_file_name(FILE)
}

/// Was zu schreiben ist.
#[derive(Debug, PartialEq)]
pub enum Plan {
    /// Diese Datei soll genau so aussehen.
    Write { sharp_file: bool, content: Value },
    /// Das eigene Profil setzt den Shader selbst: nichts zu machen.
    Blocked,
    /// Kein Profil des Decks gefunden.
    Nothing,
}

fn own_profile(wt_settings: &str) -> Option<Map<String, Value>> {
    let v: Value = serde_json::from_str(wt_settings).ok()?;
    let list = v.get("profiles").and_then(|p| p.get("list").or(Some(p))).and_then(Value::as_array)?;
    list.iter()
        .filter_map(Value::as_object)
        .find(|p| p.get("name").and_then(Value::as_str) == Some(PROFILE) && p.get("source").and_then(Value::as_str) != Some(SOURCE))
        .cloned()
}

fn set_keys(profile: &mut Map<String, Value>, light: bool, shader: Option<&str>) {
    profile.remove(SHADER_KEY);
    match shader.filter(|s| light && !s.is_empty()) {
        Some(sh) => {
            profile.insert(SMOOTHING_KEY.into(), "grayscale".into());
            profile.insert(SHADER_KEY.into(), sh.into());
        }
        // Ohne Shader hält nichts ClearType auf, auch im hellen Schema nicht.
        None => {
            profile.insert(SMOOTHING_KEY.into(), "cleartype".into());
        }
    }
}

/// Aus den Einstellungen des Terminals und dem Fragment des Decks (falls vorhanden)
/// ableiten, welche Datei wie aussehen soll.
pub fn plan(wt_settings: &str, fragment: Option<&str>, light: bool, shader: Option<&str>) -> Plan {
    if let Some(own) = own_profile(wt_settings) {
        if own.contains_key(SHADER_KEY) {
            return Plan::Blocked;
        }
        let Some(guid) = own.get("guid").and_then(Value::as_str) else { return Plan::Nothing };
        let mut p = Map::new();
        p.insert("updates".into(), guid.into());
        set_keys(&mut p, light, shader);
        return Plan::Write { sharp_file: true, content: json!({ "profiles": [p] }) };
    }
    let Some(mut content) = fragment.and_then(|f| serde_json::from_str::<Value>(f).ok()) else { return Plan::Nothing };
    let Some(profile) = content.get_mut("profiles").and_then(|p| p.get_mut(0)).and_then(Value::as_object_mut) else {
        return Plan::Nothing;
    };
    set_keys(profile, light, shader);
    Plan::Write { sharp_file: false, content }
}

/// Was [`apply`] getan hat.
#[derive(Debug, PartialEq, Eq)]
pub enum Done {
    Unchanged,
    Written,
    Blocked,
}

/// Den Plan in `dir` (Fragment-Ordner des Decks) umsetzen und das Terminal neu lesen
/// lassen. Schreibt nur, wenn sich etwas ändert.
pub fn apply_in(dir: &Path, wt_settings: &Path, light: bool, shader: Option<&str>) -> std::io::Result<Done> {
    let (main, sharp) = (dir.join(crate::wt_fragment::FILE), dir.join(FILE));
    let settings = std::fs::read_to_string(wt_settings).unwrap_or_default();
    let fragment = std::fs::read_to_string(&main).ok();
    let (path, content) = match plan(&settings, fragment.as_deref(), light, shader) {
        Plan::Write { sharp_file, content } => (if sharp_file { sharp } else { main }, content),
        Plan::Blocked => return Ok(Done::Blocked),
        Plan::Nothing => return Ok(Done::Unchanged),
    };
    let want = serde_json::to_vec_pretty(&content)?;
    if std::fs::read(&path).is_ok_and(|have| have == want) {
        return Ok(Done::Unchanged);
    }
    std::fs::create_dir_all(dir)?;
    deck_core::paths::atomic_write(&path, &want)?;
    if wt_settings.exists() {
        std::fs::File::options().write(true).open(wt_settings)?.set_modified(std::time::SystemTime::now())?;
    }
    Ok(Done::Written)
}

/// Wie [`apply_in`], an den echten Orten.
pub fn apply(light: bool) -> std::io::Result<Done> {
    guard::check("Windows-Terminal-Fragment ändern")?;
    let shader = crate::look::LookPaths::real().shader();
    let shader = shader.exists().then(|| shader.to_string_lossy().into_owned());
    let dir = fragment_path().parent().map(Path::to_path_buf).unwrap_or_default();
    apply_in(&dir, &crate::wt_fragment::wt_settings_path(), light, shader.as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;

    const OWN: &str = r#"{"profiles":{"list":[{"name":"Agent Deck","guid":"{abc}","font":{"face":"IBM Plex Mono"}}]}}"#;
    const NONE: &str = r#"{"profiles":{"list":[{"name":"PowerShell","guid":"{x}"},{"name":"Agent Deck","source":"AgentDeck","guid":"{gen}"}]}}"#;

    fn frag() -> String {
        crate::wt_fragment::fragment(None, "pwsh.exe -NoLogo", Some("C:\\s.hlsl")).to_string()
    }

    fn profile(plan: Plan) -> (bool, Map<String, Value>) {
        let Plan::Write { sharp_file, content } = plan else { panic!("{plan:?}") };
        (sharp_file, content["profiles"][0].as_object().unwrap().clone())
    }

    #[test]
    fn dark_drops_the_shader_and_turns_cleartype_on() {
        let (sharp, p) = profile(plan(NONE, Some(&frag()), false, Some("C:\\s.hlsl")));
        assert!(!sharp, "das Profil aus dem Fragment wird dort umgestellt");
        assert_eq!(p.get(SMOOTHING_KEY), Some(&json!("cleartype")));
        assert!(!p.contains_key(SHADER_KEY));
        assert_eq!(p.get("name"), Some(&json!(PROFILE)), "der Rest des Profils bleibt");
    }

    #[test]
    fn light_keeps_the_shader_and_grayscale() {
        let (_, p) = profile(plan(NONE, Some(&frag()), true, Some("C:\\s.hlsl")));
        assert_eq!(p.get(SHADER_KEY), Some(&json!("C:\\s.hlsl")));
        assert_eq!(p.get(SMOOTHING_KEY), Some(&json!("grayscale")));
    }

    #[test]
    fn without_a_shader_file_light_gets_cleartype_too() {
        let (_, p) = profile(plan(NONE, Some(&frag()), true, None));
        assert_eq!(p.get(SMOOTHING_KEY), Some(&json!("cleartype")));
        assert!(!p.contains_key(SHADER_KEY));
    }

    #[test]
    fn an_own_profile_is_extended_by_a_separate_fragment_and_never_rewritten() {
        let (sharp, p) = profile(plan(OWN, None, false, Some("C:\\s.hlsl")));
        assert!(sharp);
        assert_eq!(p.get("updates"), Some(&json!("{abc}")));
        assert_eq!(p.len(), 2, "nur Bezug und Glättung: {p:?}");
    }

    #[test]
    fn an_own_profile_that_sets_the_shader_itself_wins() {
        let own = OWN.replace("\"guid\"", "\"experimental.pixelShaderPath\":\"x\",\"guid\"");
        assert_eq!(plan(&own, None, false, None), Plan::Blocked);
    }

    #[test]
    fn nothing_happens_without_a_deck_profile() {
        assert_eq!(plan(NONE, None, false, None), Plan::Nothing);
        assert_eq!(plan("kein json", None, false, None), Plan::Nothing);
    }

    #[test]
    fn a_change_is_written_once_and_touches_the_terminal_settings() {
        let tmp = tempfile::tempdir().unwrap();
        let settings = tmp.path().join("settings.json");
        std::fs::write(&settings, OWN).unwrap();
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
        std::fs::File::options().write(true).open(&settings).unwrap().set_modified(old).unwrap();
        let dir = tmp.path().join("AgentDeck");
        assert_eq!(apply_in(&dir, &settings, false, None).unwrap(), Done::Written);
        assert!(dir.join(FILE).exists());
        assert!(std::fs::metadata(&settings).unwrap().modified().unwrap() > old + std::time::Duration::from_secs(60));
        assert_eq!(std::fs::read_to_string(&settings).unwrap(), OWN, "der Inhalt bleibt");
        assert_eq!(apply_in(&dir, &settings, false, None).unwrap(), Done::Unchanged);
        assert_eq!(apply_in(&dir, &settings, true, Some("C:\\s.hlsl")).unwrap(), Done::Written);
    }
}
