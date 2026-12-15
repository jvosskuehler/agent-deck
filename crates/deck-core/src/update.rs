//! Selbst-Update: welches Release neuer ist, welche Dateien es braucht und wann das Deck
//! nachsieht oder installiert. Geladen und installiert wird in `deck_services::updater`.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Das Repo, dessen neuestes Release das Deck installiert (wie `install.ps1 -Download`).
pub const RELEASE_REPO: &str = "jvosskuehler/agent-deck";
/// `deck_settings.json`: `false` schaltet das Selbst-Update ab. Fehlt der Schlüssel, ist es an.
pub const SETTING: &str = "auto_update";

/// Der erste Blick kommt etwas nach dem Start, wenn das Deck steht.
pub const FIRST_CHECK_S: f64 = 120.0;
pub const CHECK_EVERY_S: f64 = 6.0 * 3600.0;
/// GitHub nicht erreichbar: eher wieder versuchen als erst in sechs Stunden.
pub const RETRY_S: f64 = 3600.0;
/// Ein Installer, der eine Version nicht hinbekommt, läuft dafür höchstens so oft, mit
/// mindestens [`TRY_AGAIN_S`] dazwischen. Sonst startete das Deck jede Runde neu.
pub const MAX_TRIES: u32 = 3;
pub const TRY_AGAIN_S: f64 = 24.0 * 3600.0;

pub fn enabled(settings: &serde_json::Map<String, Value>) -> bool {
    settings.get(SETTING).and_then(Value::as_bool).unwrap_or(true)
}

/// `v1.2.3` oder `1.2.3`; Vorabversionen (`-rc1`) und alles andere: `None`.
pub fn parse_version(s: &str) -> Option<(u64, u64, u64)> {
    let mut parts = s.trim().trim_start_matches('v').split('.');
    let mut next = || parts.next()?.parse::<u64>().ok();
    let v = (next()?, next()?, next()?);
    parts.next().is_none().then_some(v)
}

/// Ist `tag` eine neuere Version als `current`? Unlesbares ist nie neuer.
pub fn is_newer(current: &str, tag: &str) -> bool {
    match (parse_version(current), parse_version(tag)) {
        (Some(c), Some(t)) => t > c,
        _ => false,
    }
}

/// Was ein Release zum Installieren mitbringen muss: das Paket und den Installer daneben.
#[derive(Debug, Clone, PartialEq)]
pub struct Release {
    pub tag: String,
    pub zip_name: String,
    pub zip_url: String,
    pub zip_size: u64,
    pub script_url: String,
    pub script_size: u64,
}

/// Aus der Antwort von `/releases/latest`; ohne Paket oder Installer `None`.
pub fn pick(release: &Value) -> Option<Release> {
    if release.get("draft").and_then(Value::as_bool) == Some(true) || release.get("prerelease").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    let tag = release.get("tag_name")?.as_str()?.to_string();
    parse_version(&tag)?;
    let assets = release.get("assets")?.as_array()?;
    let asset = |pred: &dyn Fn(&str) -> bool| {
        assets.iter().find_map(|a| {
            let name = a.get("name")?.as_str()?;
            if !pred(name) {
                return None;
            }
            Some((name.to_string(), a.get("browser_download_url")?.as_str()?.to_string(), a.get("size")?.as_u64()?))
        })
    };
    let (zip_name, zip_url, zip_size) = asset(&|n| is_package_name(n))?;
    let (_, script_url, script_size) = asset(&|n| n == "install.ps1")?;
    let from_github = |u: &str| u.starts_with("https://github.com/");
    (from_github(&zip_url) && from_github(&script_url)).then_some(Release { tag, zip_name, zip_url, zip_size, script_url, script_size })
}

/// `agent-deck-<version>-win-x64.zip` (wie `install.ps1` es sucht), ohne Pfadteile.
fn is_package_name(n: &str) -> bool {
    n.starts_with("agent-deck-")
        && n.ends_with("-win-x64.zip")
        && n.len() > "agent-deck--win-x64.zip".len()
        && n.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_'))
}

/// Ein begonnener Installationslauf (`update.json`): für welche Version, wie oft, wann zuletzt.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Attempt {
    pub tag: String,
    pub tries: u32,
    pub last_try: f64,
}

/// Darf der Installer für `tag` (wieder) laufen?
pub fn may_try(last: Option<&Attempt>, tag: &str, now: f64) -> bool {
    match last {
        Some(a) if a.tag == tag => a.tries < MAX_TRIES && now - a.last_try >= TRY_AGAIN_S,
        _ => true,
    }
}

/// Nach dem Neustart: hat der letzte Lauf die laufende Version installiert?
pub fn installed(last: Option<&Attempt>, current: &str) -> bool {
    last.is_some_and(|a| parse_version(&a.tag).is_some() && parse_version(&a.tag) == parse_version(current))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn release(tag: &str) -> Value {
        json!({
            "tag_name": tag, "draft": false, "prerelease": false,
            "assets": [
                {"name": "install.ps1", "size": 27552, "browser_download_url": "https://github.com/o/r/releases/download/v0.4.0/install.ps1"},
                {"name": "agent-deck-0.4.0-win-x64.zip", "size": 8300000, "browser_download_url": "https://github.com/o/r/releases/download/v0.4.0/agent-deck-0.4.0-win-x64.zip"}
            ]
        })
    }

    #[test]
    fn only_a_higher_plain_version_is_newer() {
        assert!(is_newer("0.3.1", "v0.4.0"));
        assert!(is_newer("0.3.1", "0.3.2"));
        assert!(is_newer("0.9.9", "v0.10.0"), "Zahlen, nicht Text");
        assert!(!is_newer("0.4.0", "v0.4.0"));
        assert!(!is_newer("0.4.0", "v0.3.9"));
        assert!(!is_newer("0.3.1", "v0.4.0-rc1"), "keine Vorabversionen");
        assert!(!is_newer("unbekannt", "v0.4.0"));
    }

    #[test]
    fn a_release_needs_the_package_and_the_installer() {
        let r = pick(&release("v0.4.0")).unwrap();
        assert_eq!(r.tag, "v0.4.0");
        assert_eq!(r.zip_name, "agent-deck-0.4.0-win-x64.zip");
        assert_eq!(r.zip_size, 8300000);
        assert!(r.script_url.ends_with("/install.ps1"));

        let mut no_script = release("v0.4.0");
        no_script["assets"].as_array_mut().unwrap().remove(0);
        assert_eq!(pick(&no_script), None);

        let mut draft = release("v0.4.0");
        draft["prerelease"] = json!(true);
        assert_eq!(pick(&draft), None);
    }

    #[test]
    fn files_from_anywhere_but_github_or_with_odd_names_are_ignored() {
        let mut elsewhere = release("v0.4.0");
        elsewhere["assets"][1]["browser_download_url"] = json!("https://example.com/agent-deck-0.4.0-win-x64.zip");
        assert_eq!(pick(&elsewhere), None);

        let mut odd = release("v0.4.0");
        odd["assets"][1]["name"] = json!("agent-deck-..\\..\\x-win-x64.zip");
        assert_eq!(pick(&odd), None);
    }

    #[test]
    fn a_failing_installer_gets_three_tries_a_day_apart() {
        let a = |tries| Attempt { tag: "v0.4.0".into(), tries, last_try: 1000.0 };
        assert!(may_try(None, "v0.4.0", 0.0));
        assert!(!may_try(Some(&a(1)), "v0.4.0", 1000.0 + 60.0));
        assert!(may_try(Some(&a(1)), "v0.4.0", 1000.0 + TRY_AGAIN_S));
        assert!(!may_try(Some(&a(MAX_TRIES)), "v0.4.0", 1e12));
        assert!(may_try(Some(&a(MAX_TRIES)), "v0.4.1", 1000.0), "eine neuere Version fängt neu an");
    }

    #[test]
    fn the_restarted_deck_sees_whether_the_install_took() {
        let a = Attempt { tag: "v0.4.0".into(), tries: 1, last_try: 0.0 };
        assert!(installed(Some(&a), "0.4.0"));
        assert!(!installed(Some(&a), "0.3.1"));
        assert!(!installed(None, "0.4.0"));
    }

    #[test]
    fn the_update_is_on_unless_switched_off() {
        let off: serde_json::Map<String, Value> = serde_json::from_value(json!({"auto_update": false})).unwrap();
        assert!(enabled(&serde_json::Map::new()));
        assert!(!enabled(&off));
    }
}
