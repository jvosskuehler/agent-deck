//! Welchem Konto die Agenten auf dem Server folgen.
//!
//! Wie auf dem Laptop dem Standardkonto, solange es auch dort angemeldet ist. Sonst bleibt
//! jeder, wo er läuft, und verlässt sein Konto erst, wenn es fällig oder dort abgemeldet
//! ist. [`Choice::signed_in`] meint hier immer die Anmeldung auf dem Server.

use crate::account_choice::{Choice, target};

fn find<'a, 'b>(choices: &'b [Choice<'a>], id: &str) -> Option<&'b Choice<'a>> {
    choices.iter().find(|c| c.id == id)
}

fn signed_in(choices: &[Choice], id: &str) -> bool {
    find(choices, id).is_some_and(|c| c.signed_in)
}

fn any<'a>(choices: &[Choice<'a>]) -> Option<&'a str> {
    choices.iter().find(|c| c.signed_in).map(|c| c.id)
}

/// Welchem Konto ein nicht festgelegter Agent folgt, der gerade unter `running` läuft.
pub fn follows<'a>(default: &'a str, running: &'a str, choices: &[Choice<'a>]) -> &'a str {
    if signed_in(choices, default) {
        return default;
    }
    if find(choices, running).is_some_and(|c| c.signed_in && !c.standing.due()) {
        return running;
    }
    let other = target(choices, Some(running));
    other.or_else(|| any(choices).filter(|_| !signed_in(choices, running))).unwrap_or(running)
}

/// Unter welchem Konto ein neuer Agent startet, oder einer, der unter `wanted` lief.
pub fn starts<'a>(wanted: &'a str, choices: &[Choice<'a>]) -> &'a str {
    if signed_in(choices, wanted) {
        return wanted;
    }
    target(choices, None).or_else(|| any(choices)).unwrap_or(wanted)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::account_choice::Standing;

    fn c(id: &str, signed_in: bool, session: i64) -> Choice<'_> {
        Choice { id, signed_in, standing: Standing { session: Some(session), week: Some(0), week_resets_at: None } }
    }

    #[test]
    fn agents_on_the_server_follow_the_default_only_where_it_is_signed_in_there() {
        assert_eq!(follows("a2", "main", &[c("main", true, 10), c("a2", true, 10)]), "a2");
        assert_eq!(follows("a2", "main", &[c("main", true, 10), c("a2", false, 10)]), "main");
    }

    #[test]
    fn without_the_default_there_an_agent_leaves_only_a_full_or_signed_out_account() {
        let there = |main: Choice<'static>| [main, c("a2", false, 0), c("a3", true, 20)];
        assert_eq!(follows("a2", "main", &there(c("main", true, 97))), "main");
        assert_eq!(follows("a2", "main", &there(c("main", true, 98))), "a3");
        assert_eq!(follows("a2", "main", &there(c("main", false, 10))), "a3");
        assert_eq!(follows("a2", "main", &[c("main", true, 99), c("a2", false, 0), c("a3", true, 95)]), "main", "kein Konto mit Luft");
        assert_eq!(follows("a2", "main", &[c("main", false, 0), c("a2", false, 0)]), "main", "nirgends angemeldet: bleiben");
    }

    #[test]
    fn a_new_agent_never_starts_under_an_account_missing_there_while_another_is_signed_in() {
        assert_eq!(starts("a2", &[c("main", true, 99), c("a2", true, 99)]), "a2");
        assert_eq!(starts("a2", &[c("main", true, 99), c("a2", false, 0)]), "main");
        assert_eq!(starts("a2", &[c("main", false, 0), c("a2", false, 0)]), "a2", "dort steht dann die Anmeldung");
    }
}
