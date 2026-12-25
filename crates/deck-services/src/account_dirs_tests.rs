//! Konto-Ordner gegen einen Wegwerf-Ordner, mit echten Junctions: vor allem, dass das
//! Entfernen nie durch eine Verknüpfung hindurch löscht.

use std::fs;
use std::path::{Path, PathBuf};

use deck_win::junction::{self, Entry};
use serde_json::{Value, json};

use super::*;

/// Ein Hauptkonto mit etwas Inhalt: zwei geteilte Ordner, zwei geteilte Dateien, die
/// eigene Anmeldung und ein Eintrag, der nicht auf der Liste steht.
fn main_account(root: &Path) -> (PathBuf, PathBuf) {
    let main = root.join("haupt").join(".claude");
    fs::create_dir_all(main.join("projects").join("C--repo")).unwrap();
    fs::write(main.join("projects").join("C--repo").join("chat.jsonl"), "verlauf").unwrap();
    fs::create_dir_all(main.join("skills")).unwrap();
    fs::write(main.join("skills").join("marke.txt"), "bleibt").unwrap();
    fs::write(main.join("settings.json"), r#"{"language":"german"}"#).unwrap();
    fs::write(main.join("CLAUDE.md"), "Regeln").unwrap();
    fs::write(main.join(CREDENTIALS), r#"{"claudeAiOauth":{"accessToken":"geheim"}}"#).unwrap();
    fs::create_dir_all(main.join("statsig")).unwrap();
    let main_json = root.join("haupt").join(".claude.json");
    fs::write(&main_json, json!({"oauthAccount": {"emailAddress": "A@Example.org"}, "projects": {"C:/repo": {"hasTrustDialogAccepted": true}}}).to_string()).unwrap();
    (main, main_json)
}

#[test]
fn a_new_account_shares_only_the_listed_entries_and_gets_its_own_claude_json_without_the_sign_in() {
    let tmp = tempfile::tempdir().unwrap();
    let (main, main_json) = main_account(tmp.path());
    let dir = tmp.path().join("accounts").join("a2");

    let report = create_in(&main, &main_json, &dir).unwrap();
    assert!(report.failed.is_empty(), "{report:?}");
    let names: Vec<&str> = report.linked.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["projects", "skills", "settings.json", "CLAUDE.md"], "nur was es im Hauptkonto gibt");
    assert_eq!(report.linked[3].1, LinkKind::Import);
    assert_eq!(fs::read_to_string(dir.join("CLAUDE.md")).unwrap(), memory_import(&main, Path::new(r"C:\nirgends")));
    assert_eq!(report.linked[0].1, LinkKind::Junction);
    assert!(report.summary().unwrap().starts_with("verknüpft: projects (Junction), skills (Junction)"));

    assert_eq!(junction::entry(&dir.join("projects")), Entry::DirLink);
    assert_eq!(fs::read_to_string(dir.join("projects").join("C--repo").join("chat.jsonl")).unwrap(), "verlauf");
    assert_eq!(fs::read_to_string(dir.join("settings.json")).unwrap(), r#"{"language":"german"}"#);
    assert_eq!(junction::entry(&dir.join(CREDENTIALS)), Entry::Missing, "die Anmeldung wird nie geteilt");
    assert_eq!(junction::entry(&dir.join("statsig")), Entry::Missing, "nicht auf der Liste: nicht geteilt");
    assert!(dir.join(MARKER).is_file());

    let own: Value = serde_json::from_str(&fs::read_to_string(dir.join(CLAUDE_JSON)).unwrap()).unwrap();
    assert!(own.get("oauthAccount").is_none(), "ohne die Anmeldung des Hauptkontos");
    assert_eq!(own["projects"]["C:/repo"]["hasTrustDialogAccepted"], true);
}

#[test]
fn the_repair_pass_links_what_appeared_later_and_leaves_existing_entries_alone() {
    let tmp = tempfile::tempdir().unwrap();
    let (main, main_json) = main_account(tmp.path());
    let dir = tmp.path().join("a2");
    create_in(&main, &main_json, &dir).unwrap();
    assert_eq!(link_missing(&main, &dir), LinkReport::default(), "nichts fehlt: nichts getan");
    assert_eq!(LinkReport::default().summary(), None);

    fs::create_dir_all(main.join("commands")).unwrap();
    fs::write(main.join("keybindings.json"), "{}").unwrap();
    // Aus der geteilten Datei ist im Konto eine eigene geworden: sie bleibt.
    fs::remove_file(dir.join("CLAUDE.md")).unwrap();
    fs::write(dir.join("CLAUDE.md"), "eigene Regeln").unwrap();
    // Die eigene `.claude.json` wird nie überschrieben.
    fs::write(dir.join(CLAUDE_JSON), r#"{"eigen":1}"#).unwrap();

    let report = create_in(&main, &main_json, &dir).unwrap();
    assert_eq!(report.linked.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), ["commands", "keybindings.json"]);
    assert_eq!(fs::read_to_string(dir.join("CLAUDE.md")).unwrap(), "eigene Regeln");
    assert_eq!(fs::read_to_string(main.join("CLAUDE.md")).unwrap(), "Regeln");
    assert_eq!(fs::read_to_string(dir.join(CLAUDE_JSON)).unwrap(), r#"{"eigen":1}"#);
}

#[test]
fn the_claude_md_import_uses_the_tilde_form_for_the_usual_main_folder() {
    let home = Path::new(r"C:\Users\jemand");
    assert_eq!(memory_import(&home.join(".claude"), home), "@~/.claude/CLAUDE.md\n");
    assert_eq!(memory_import(Path::new(r"D:\konto\.claude"), home), "@D:/konto/.claude/CLAUDE.md\n");
}

#[test]
fn a_linked_claude_md_from_older_versions_becomes_an_import_and_the_main_file_stays() {
    let tmp = tempfile::tempdir().unwrap();
    let (main, _) = main_account(tmp.path());
    let dir = tmp.path().join("a2");
    fs::create_dir_all(&dir).unwrap();
    if std::os::windows::fs::symlink_file(main.join("CLAUDE.md"), dir.join("CLAUDE.md")).is_err() {
        return; // ohne Entwicklermodus gibt es keinen Symlink, den es zu ersetzen gäbe
    }
    let report = link_missing(&main, &dir);
    assert!(report.linked.contains(&("CLAUDE.md".to_string(), LinkKind::Import)), "{report:?}");
    assert_eq!(junction::entry(&dir.join("CLAUDE.md")), Entry::File);
    assert_eq!(fs::read_to_string(main.join("CLAUDE.md")).unwrap(), "Regeln");
}

#[test]
fn removing_an_account_never_deletes_through_a_link_into_the_main_account() {
    let tmp = tempfile::tempdir().unwrap();
    let (main, main_json) = main_account(tmp.path());
    let dir = tmp.path().join("accounts").join("a2");
    create_in(&main, &main_json, &dir).unwrap();
    // Was dem Konto selbst gehört: Anmeldung, Zwischenspeicher mit Unterordnern, eine
    // schreibgeschützte Datei, und eine Junction tief in einem eigenen Ordner.
    fs::write(dir.join(CREDENTIALS), "{}").unwrap();
    fs::create_dir_all(dir.join("cache").join("tief")).unwrap();
    fs::write(dir.join("cache").join("tief").join("x.bin"), "x").unwrap();
    let locked = dir.join("stats-cache.json");
    fs::write(&locked, "{}").unwrap();
    let mut perm = fs::metadata(&locked).unwrap().permissions();
    perm.set_readonly(true);
    fs::set_permissions(&locked, perm).unwrap();
    junction::create(&dir.join("cache").join("verweis"), &main.join("skills")).unwrap();

    remove_in(&dir).unwrap();

    assert_eq!(junction::entry(&dir), Entry::Missing, "der Konto-Ordner ist weg");
    assert_eq!(fs::read_to_string(main.join("skills").join("marke.txt")).unwrap(), "bleibt", "Ziel der Junction unberührt");
    assert_eq!(fs::read_to_string(main.join("projects").join("C--repo").join("chat.jsonl")).unwrap(), "verlauf");
    assert_eq!(fs::read_to_string(main.join("settings.json")).unwrap(), r#"{"language":"german"}"#);
    assert_eq!(fs::read_to_string(main.join("CLAUDE.md")).unwrap(), "Regeln");
    assert!(main.join(CREDENTIALS).is_file() && main_json.is_file());
    remove_in(&dir).unwrap();
}

#[test]
fn a_folder_the_deck_did_not_create_is_never_emptied() {
    let tmp = tempfile::tempdir().unwrap();
    let (main, main_json) = main_account(tmp.path());
    // Ein verschriebener Pfad in den Einstellungen zeigt auf das Hauptkonto selbst.
    assert_eq!(remove_in(&main).unwrap_err().kind(), std::io::ErrorKind::InvalidInput);
    assert!(main.join("skills").join("marke.txt").is_file());
    assert_eq!(remove_in(&main.join("settings.json")).unwrap_err().kind(), std::io::ErrorKind::InvalidInput);

    // Der Pfad ist selbst eine Junction auf das Hauptkonto: nur sie geht weg.
    let alias = tmp.path().join("alias");
    junction::create(&alias, &main).unwrap();
    remove_in(&alias).unwrap();
    assert_eq!(junction::entry(&alias), Entry::Missing);
    assert!(main.join("skills").join("marke.txt").is_file());

    // Anlegen in einem fremden, nicht leeren Ordner wird abgelehnt.
    let foreign = tmp.path().join("fremd");
    fs::create_dir_all(&foreign).unwrap();
    fs::write(foreign.join("wichtig.txt"), "x").unwrap();
    assert_eq!(create_in(&main, &main_json, &foreign).unwrap_err().kind(), std::io::ErrorKind::AlreadyExists);
    assert_eq!(junction::entry(&foreign.join(MARKER)), Entry::Missing);
}

#[test]
fn an_account_is_signed_in_once_its_credentials_file_parses() {
    let tmp = tempfile::tempdir().unwrap();
    let (cred, json_path) = (tmp.path().join(CREDENTIALS), tmp.path().join(CLAUDE_JSON));
    assert_eq!(sign_in_at(&cred, &json_path), SignIn::default(), "keine Datei: nicht angemeldet");
    fs::write(&json_path, json!({"oauthAccount": {"emailAddress": " B@Example.org "}}).to_string()).unwrap();
    assert_eq!(sign_in_at(&cred, &json_path), SignIn::default(), "eine E-Mail allein ist keine Anmeldung");
    fs::write(&cred, "{ halb geschrie").unwrap();
    assert!(!sign_in_at(&cred, &json_path).signed_in);
    fs::write(&cred, r#"{"claudeAiOauth":{"accessToken":"x"}}"#).unwrap();
    assert_eq!(sign_in_at(&cred, &json_path), SignIn { signed_in: true, mail: Some("b@example.org".into()), owner: None });
}

#[test]
fn the_real_implementation_refuses_to_touch_anything_while_effects_are_forbidden() {
    let tmp = tempfile::tempdir().unwrap();
    let (main, main_json) = main_account(tmp.path());
    let dir = tmp.path().join("a2");
    assert!(DiskAccountDirs.create(&main, &main_json, &dir).is_err());
    assert_eq!(junction::entry(&dir), Entry::Missing);
    assert!(DiskAccountDirs.remove(&main).is_err());
    assert_eq!(DiskAccountDirs.repair(&main, &dir), LinkReport::default());
}
