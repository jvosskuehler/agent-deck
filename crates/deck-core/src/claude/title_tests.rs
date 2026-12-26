use super::*;

fn rules() -> TitleRules {
    TitleRules { free_until: 3, every: 2, confirm: 2 }
}

fn state(title: &str, cand: &str, hits: u32, checked_at: usize) -> TitleState {
    TitleState { title: title.into(), cand: cand.into(), hits, checked_at }
}

#[test]
fn until_the_third_prompt_every_proposal_applies_at_once() {
    let s1 = decide(&TitleState::default(), Some("Mails: landen im Spam"), 1, rules());
    assert_eq!(s1, state("Mails: landen im Spam", "", 0, 1));
    let s2 = decide(&s1, Some("Mails: DMARC"), 2, rules());
    let s3 = decide(&s2, Some("Mails: Absender prüfen"), 3, rules());
    assert_eq!(s3, state("Mails: Absender prüfen", "", 0, 3));
    assert_eq!(decide(&s3, Some("Matrixbot: Sprachnachrichten"), 5, rules()).title, "Mails: Absender prüfen", "ab dann bremst die Bestätigung");
}

#[test]
fn one_prompt_is_checked_once() {
    let s = state("Mails: Spam", "", 0, 2);
    assert_eq!(decide(&s, Some("Mails: DMARC"), 2, rules()), s);
    assert_eq!(decide(&TitleState::default(), Some("Mails: DMARC"), 0, rules()), TitleState::default());
}

#[test]
fn a_long_chat_without_a_title_gets_its_first_one_at_once() {
    let s = decide(&TitleState::default(), Some("Mails: landen im Spam"), 30, rules());
    assert_eq!(s, state("Mails: landen im Spam", "", 0, 30));
}

#[test]
fn between_checks_proposals_are_ignored() {
    let s = state("Mails: landen im Spam", "", 0, 3);
    assert_eq!(decide(&s, Some("Matrixbot: Sprachnachrichten"), 4, rules()), s);
}

#[test]
fn a_side_question_seen_once_does_not_change_the_title() {
    let s0 = state("Kundenservice: Prompt für LLM", "", 0, 3);
    let s1 = decide(&s0, Some("Monorepo: Management API archivieren"), 5, rules());
    assert_eq!(s1.title, "Kundenservice: Prompt für LLM");
    assert_eq!(s1.cand, "Monorepo: Management API archivieren");
    // Bei der nächsten Prüfung ist das Thema wieder das alte: der Vormerker fällt weg.
    let s2 = decide(&s1, Some("Kundenservice: Prompt für LLM"), 7, rules());
    assert_eq!(s2, state("Kundenservice: Prompt für LLM", "", 0, 7));
}

#[test]
fn a_new_topic_wins_after_two_checks_in_a_row() {
    let s0 = state("Kundenservice: Verlauf", "", 0, 3);
    let s1 = decide(&s0, Some("Kundenservice: Prompt für LLM"), 5, rules());
    let s2 = decide(&s1, Some("kundenservice:  Prompt für LLM"), 7, rules());
    assert_eq!(s2.title, "kundenservice:  Prompt für LLM");
    assert_eq!((s2.cand.as_str(), s2.hits), ("", 0));
}

#[test]
fn two_different_new_proposals_do_not_add_up() {
    let s0 = state("Kundenservice: Verlauf", "", 0, 3);
    let s1 = decide(&s0, Some("Mails: Spam"), 5, rules());
    let s2 = decide(&s1, Some("Matrixbot: Sprachnachrichten"), 7, rules());
    assert_eq!(s2.title, "Kundenservice: Verlauf");
    assert_eq!((s2.cand.as_str(), s2.hits), ("Matrixbot: Sprachnachrichten", 1));
}

#[test]
fn a_missing_proposal_is_no_check() {
    let s = state("Mails: Spam", "", 0, 3);
    assert_eq!(decide(&s, None, 5, rules()), s);
}

#[test]
fn clean_keeps_area_and_topic() {
    assert_eq!(clean("Kundenservice: Prompt für LLM").as_deref(), Some("Kundenservice: Prompt für LLM"));
    assert_eq!(clean("  **„Mails: landen im Spam.“** ").as_deref(), Some("Mails: landen im Spam"));
}

#[test]
fn clean_drops_ticket_and_pr_numbers() {
    assert_eq!(clean("Matrixbot: DEMO-4267 Sprachnachrichten").as_deref(), Some("Matrixbot: Sprachnachrichten"));
    assert_eq!(clean("Kundenservice: Prompt für LLM (PR #359)").as_deref(), Some("Kundenservice: Prompt für LLM"));
    assert_eq!(clean("Kundenservice: Tiefe für $42664").as_deref(), Some("Kundenservice: Tiefe für"));
}

#[test]
fn clean_replaces_dashes() {
    assert_eq!(clean("Mails: Spam – DMARC").as_deref(), Some("Mails: Spam, DMARC"));
}

#[test]
fn clean_rejects_titles_without_area() {
    assert_eq!(clean("Prompt für LLM"), None);
    assert_eq!(clean(": Prompt"), None);
    assert_eq!(clean("Kundenservice:"), None);
}

#[test]
fn clean_caps_the_length() {
    let t = clean(&format!("Kundenservice: {}", "sehr lang ".repeat(10))).unwrap();
    assert_eq!(char_len(&t), TITLE_MAX);
    assert!(t.ends_with('…'));
}

#[test]
fn areas_are_listed_newest_first_and_old_ones_drop_out() {
    let dir = tempfile::tempdir().unwrap();
    let day = 86_400.0;
    remember_area(dir.path(), "Mails: Spam", 1000.0 * day);
    remember_area(dir.path(), "Kundenservice: Verlauf", 1010.0 * day);
    remember_area(dir.path(), "Matrixbot: Sprachnachrichten", 1020.0 * day);
    assert_eq!(recent_areas(dir.path(), 1035.0 * day), vec!["Matrixbot", "Kundenservice"]);
}

#[test]
fn an_area_in_other_case_replaces_the_old_spelling() {
    let dir = tempfile::tempdir().unwrap();
    remember_area(dir.path(), "kundenservice: Verlauf", 10.0);
    remember_area(dir.path(), "Kundenservice: Prompt", 20.0);
    assert_eq!(recent_areas(dir.path(), 30.0), vec!["Kundenservice"]);
}

#[test]
fn the_instruction_offers_title_pending_title_and_areas() {
    let s = state("Kundenservice: Verlauf", "Mails: Spam", 1, 6);
    let text = instruction("german", &s, &["Kundenservice".into(), "Mails".into()]);
    assert!(text.contains("Titel: Bereich: Thema"));
    assert!(text.contains("Schon benutzte Bereiche: Kundenservice, Mails."));
    assert!(text.contains("Aktueller Titel: Kundenservice: Verlauf."));
    assert!(text.contains("Vorgemerkter neuer Titel: Mails: Spam."));
}

#[test]
fn the_title_line_is_read_and_stays_out_of_the_briefing() {
    let raw = "Ziel: Spam beheben\nStand: Test 7,8\nWartet auf dich: nichts\nNächster Schritt: DMARC setzen\nTitel: Mails: landen im Spam";
    let b = crate::claude::briefing::parse(raw).unwrap();
    assert_eq!(b.next, "DMARC setzen");
    assert_eq!(crate::claude::briefing::parse_title(raw).as_deref(), Some("Mails: landen im Spam"));
    assert_eq!(crate::claude::briefing::parse_title("Ziel: x\nStand: y"), None);
}

#[test]
fn a_repo_name_is_no_area() {
    for t in ["my-service: Rollen", "apps/web: Rollen", "data_store: Rollen"] {
        assert_eq!(clean(t), None, "{t}");
    }
    for t in ["Feature-Flags: Rollen", "my-service API: Rollen", "iced: Rollen"] {
        assert_eq!(clean(t).as_deref(), Some(t));
    }
    let dir = tempfile::tempdir().unwrap();
    remember_area(dir.path(), "my-service: Rollen", 10.0);
    remember_area(dir.path(), "Mails: Spam", 10.0);
    assert_eq!(recent_areas(dir.path(), 20.0), vec!["Mails"], "auch ein alter Eintrag wird nicht mehr angeboten");
}

#[test]
fn prompts_typed_by_the_deck_do_not_count() {
    use crate::account_rules::*;
    let user = |t: &str| json!({"type": "user", "message": {"content": t}});
    let mut records = vec![user("Warum landen die Mails im Spam?")];
    for lang in [crate::i18n::Lang::German, crate::i18n::Lang::English] {
        let all = [after_limit_prompt, after_helpers_prompt, after_cut_prompt, after_crew_prompt, after_server_prompt];
        records.extend(all.iter().map(|p| user(p(lang))));
        records.extend([true, false].map(|b| user(model_restart_prompt(b, lang))));
    }
    assert_eq!(typed_prompts(&records), 1);
}

#[test]
fn a_changed_title_is_reported_once_and_kept_with_its_time() {
    use crate::claude::summary_cache::{deck_title, finish_title, read_cache};
    let dir = tempfile::tempdir().unwrap();
    let run = |t: &str, n: usize| finish_title(dir.path(), "s1", Some(&format!("Titel: {t}")), n, n as f64, rules());
    assert_eq!(run("Mails: Spam", 1).as_deref(), Some("Mails: Spam"));
    assert_eq!(run("Mails: Spam", 2), None);
    assert_eq!(run("Matrixbot: Sprache", 5), None, "erst vorgemerkt");
    assert_eq!(run("Matrixbot: Sprache", 7).as_deref(), Some("Matrixbot: Sprache"));
    assert_eq!(deck_title(dir.path(), "s1").as_deref(), Some("Matrixbot: Sprache"));
    let history = read_cache(dir.path(), "s1").unwrap()["title_history"].clone();
    assert_eq!(history, json!([{"title": "Mails: Spam", "prompts": 1, "ts": 1.0}, {"title": "Matrixbot: Sprache", "prompts": 7, "ts": 7.0}]));
}
