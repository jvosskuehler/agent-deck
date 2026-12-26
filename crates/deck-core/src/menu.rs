//! Die Einträge der nativen Menüs des Panels (`deck/ui/connect.py`) als Daten: jeder
//! Eintrag trägt seine Wirkung in der Menü-ID (`model|B3|opus[1m]`), denn Tauri meldet
//! beim Klick nur diese ID zurück. Gebaut und ausgeführt werden die Menüs in der App.

use crate::restore::Env;

/// Was ein Eintrag auslöst.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuAction {
    Model(String, String),
    AssignTicket(String),
    ClearTicket(String),
    Effort(String, String),
    Mode(String, String),
    Close(String),
    /// Untermenü „Konto“: den Agenten auf ein Konto festlegen; `None` = folgt dem Standard.
    Account(String, Option<String>),
    /// Untermenü „Konto“, „Jetzt wechseln“: den wartenden Umzug sofort beginnen.
    AccountNow(String),
    /// Den Chat auf den Server umziehen; `true` = sofort, auch mitten in einer Antwort.
    ToServer(String, bool),
    /// Den angemeldeten Umzug auf den Server zurücknehmen.
    StayHere(String),
    /// Kopf eines Blocks: Bindung des Buchstabens vergessen.
    Forget(String),
    /// ＋-Karte: neue Session in dieser Umgebung und diesem Ordner (Windows-Pfad).
    NewIn(Env, String),
    /// ＋-Karte: Session fortsetzen, wo sie lief (Session-ID, Ordner, wie Claude ihn meldet).
    Resume(Env, String, String),
    /// ＋-Karte: Ordner im Dialog wählen und dort in dieser Umgebung starten.
    OtherFolder(Env),
    /// Server nicht erreichbar: in diesem Block trotzdem dort bzw. auf dem Laptop starten.
    StartAt(Env, String),
    /// Ordner anheften bzw. lösen (＋-Karte, Kopf eines Blocks).
    Pin(String),
    Unpin(String),
}

impl MenuAction {
    pub fn id(&self) -> String {
        match self {
            MenuAction::Model(s, v) => format!("model|{s}|{v}"),
            MenuAction::AssignTicket(s) => format!("ticket|{s}"),
            MenuAction::ClearTicket(s) => format!("unticket|{s}"),
            MenuAction::Effort(s, v) => format!("effort|{s}|{v}"),
            MenuAction::Mode(s, v) => format!("mode|{s}|{v}"),
            MenuAction::Close(s) => format!("close|{s}"),
            MenuAction::Account(s, id) => format!("account|{s}|{}", id.as_deref().unwrap_or("")),
            MenuAction::AccountNow(s) => format!("account-now|{s}"),
            MenuAction::ToServer(s, now) => format!("to-server|{s}|{}", if *now { "now" } else { "" }),
            MenuAction::StayHere(s) => format!("stay-here|{s}"),
            MenuAction::Forget(w) => format!("forget|{w}"),
            // Ordner stehen im letzten Feld: dort dürfen sie selbst `|` enthalten.
            MenuAction::NewIn(env, f) => format!("new|{}|{f}", env.key()),
            MenuAction::Resume(env, sid, cwd) => format!("resume-{}|{sid}|{cwd}", env.key()),
            MenuAction::OtherFolder(env) => format!("other|{}", env.key()),
            MenuAction::StartAt(env, w) => format!("start-{}|{w}", env.key()),
            MenuAction::Pin(f) => format!("pin||{f}"),
            MenuAction::Unpin(f) => format!("unpin||{f}"),
        }
    }

    /// Die Wirkung aus der ID zurück. Der Wert ist das letzte Feld und darf selbst `|`
    /// enthalten; fremde IDs ergeben `None`.
    pub fn parse(id: &str) -> Option<MenuAction> {
        let mut it = id.splitn(3, '|');
        let (kind, slot) = (it.next()?, it.next()?.to_string());
        let val = it.next().map(String::from);
        Some(match (kind, val) {
            ("model", Some(v)) => MenuAction::Model(slot, v),
            ("ticket", None) => MenuAction::AssignTicket(slot),
            ("unticket", None) => MenuAction::ClearTicket(slot),
            ("effort", Some(v)) => MenuAction::Effort(slot, v),
            ("mode", Some(v)) => MenuAction::Mode(slot, v),
            ("close", None) => MenuAction::Close(slot),
            ("account", Some(v)) => MenuAction::Account(slot, Some(v).filter(|v| !v.is_empty())),
            ("account-now", None) => MenuAction::AccountNow(slot),
            ("to-server", Some(v)) => MenuAction::ToServer(slot, v == "now"),
            ("stay-here", None) => MenuAction::StayHere(slot),
            ("forget", None) => MenuAction::Forget(slot),
            ("new", Some(f)) if !f.is_empty() => MenuAction::NewIn(Env::parse(&slot)?, f),
            (k, Some(cwd)) if k.starts_with("resume-") && !slot.is_empty() && !cwd.is_empty() => {
                MenuAction::Resume(Env::parse(&k["resume-".len()..])?, slot, cwd)
            }
            (k, None) if k.starts_with("start-") => MenuAction::StartAt(Env::parse(&k["start-".len()..])?, slot),
            ("other", None) => MenuAction::OtherFolder(Env::parse(&slot)?),
            ("pin", Some(f)) if slot.is_empty() && !f.is_empty() => MenuAction::Pin(f),
            ("unpin", Some(f)) if slot.is_empty() && !f.is_empty() => MenuAction::Unpin(f),
            _ => return None,
        })
    }
}

/// Erster Buchstabe groß, der Rest klein („auto“ → „Auto“), wie Pythons `capitalize`.
/// So stehen die Modi im Menü.
pub fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c.flat_map(char::to_lowercase)).collect()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_ids_carry_their_action_and_survive_brackets_in_values() {
        for a in [
            MenuAction::Model("B3".into(), "opus[1m]".into()),
            MenuAction::AssignTicket("A1".into()),
            MenuAction::ClearTicket("A1".into()),
            MenuAction::Effort("C2".into(), "Ultracode".into()),
            MenuAction::Mode("C2".into(), "bypass".into()),
            MenuAction::Close("D4".into()),
            MenuAction::Account("D4".into(), Some("a2".into())),
            MenuAction::Account("D4".into(), None),
            MenuAction::AccountNow("D4".into()),
            MenuAction::ToServer("D4".into(), true),
            MenuAction::ToServer("D4".into(), false),
            MenuAction::StayHere("D4".into()),
            MenuAction::Forget("B".into()),
            MenuAction::NewIn(Env::Wsl, r"\\wsl.localhost\Ubuntu\home\dev\a|b".into()),
            MenuAction::NewIn(Env::Windows, r"C:\Repos\api".into()),
            MenuAction::Resume(Env::Wsl, "0a1b2c3d-0000-4000-8000-00000000000a".into(), "/home/dev/repos/api".into()),
            MenuAction::Resume(Env::Windows, "0a1b2c3d-0000-4000-8000-00000000000a".into(), r"C:\Repos\api".into()),
            MenuAction::OtherFolder(Env::Wsl),
            MenuAction::OtherFolder(Env::Windows),
            MenuAction::StartAt(Env::Remote, "A".into()),
            MenuAction::Pin(r"C:\Repos\api".into()),
            MenuAction::Unpin(r"C:\Repos\api".into()),
        ] {
            assert_eq!(MenuAction::parse(&a.id()), Some(a));
        }
        assert_eq!(MenuAction::parse("m-model"), None);
        assert_eq!(MenuAction::parse("close|A1|x"), None);
        assert_eq!(MenuAction::parse("new|wsl|"), None, "ohne Ordner kein Start");
        assert_eq!(MenuAction::parse("new||C:/r"), None, "ohne Umgebung kein Start");
        assert_eq!(MenuAction::parse("resume-wsl||/r"), None, "ohne Session kein Fortsetzen");
        assert_eq!(MenuAction::parse("resume-mac|x|/r"), None);
    }

    #[test]
    fn mode_names_are_capitalized_like_python() {
        assert_eq!(capitalize("auto"), "Auto");
        assert_eq!(capitalize("bypass"), "Bypass");
        assert_eq!(capitalize("acceptEdits"), "Acceptedits");
        assert_eq!(capitalize(""), "");
    }
}
