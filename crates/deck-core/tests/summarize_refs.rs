//! Hover-Zusammenfassung, Ticket- und PR-Nummer aus dem Chat (Python
//! `test_claude_summarize.py`). Bei der Erkennung sind Falsch-Positive das Problem.

use deck_core::claude::briefing;
use deck_core::claude::refs::*;
use deck_core::claude::summarize::*;
use deck_core::claude::ref_scan::RefScan;
use deck_core::claude::summary_cache::*;
use deck_core::paths::save_json;
use serde_json::json;

fn t(role: &str, text: &str) -> Turn {
    (role.to_string(), text.to_string())
}
fn user(text: &str) -> Vec<Turn> {
    vec![t("user", text)]
}

#[test]
fn only_typed_questions_and_answer_text_count_as_turns() {
    let lines = vec![
        json!({"type": "user", "message": {"role": "user", "content": "Bau Feature X"}}).to_string(),
        json!({"type": "assistant", "message": {"role": "assistant", "content": [
            {"type": "thinking", "thinking": "hmm"}, {"type": "text", "text": "Mache ich."},
            {"type": "tool_use", "name": "Bash", "input": {}}]}}).to_string(),
        json!({"type": "user", "message": {"role": "user", "content": [{"type": "tool_result", "content": "total 5"}]}}).to_string(),
        json!({"type": "user", "message": {"role": "user", "content": "<command-name>/x"}}).to_string(),
        json!({"type": "user", "message": {"role": "user", "content": "Caveat: nope"}}).to_string(),
        json!({"type": "system", "subtype": "info"}).to_string(),
        "   ".to_string(),
        "{kaputt".to_string(),
    ];
    assert_eq!(extract_turns(&lines), [t("user", "Bau Feature X"), t("assistant", "Mache ich.")]);
    assert_eq!(extract_turns_from_values(&[json!({"type": "user", "message": {"role": "user", "content": "Hallo"}})]), [t("user", "Hallo")]);
}

#[test]
fn the_instruction_follows_the_language_with_german_fallback() {
    assert!(briefing::instruction("english").contains("Waiting on you:"));
    assert!(briefing::instruction("german").contains("Wartet auf dich:"));
    assert_eq!(briefing::instruction("klingon"), briefing::instruction("german"));
}

#[test]
fn the_project_folder_name_replaces_everything_but_ascii_alnum() {
    assert_eq!(enc_cwd(r"C:\Users\Max Müßig\Projekte\agent-deck"), "C--Users-Max-M--ig-Projekte-agent-deck");
    assert_eq!(enc_cwd(""), "");
}

#[test]
fn a_plain_jira_key_is_found_with_or_without_configured_project() {
    assert_eq!(find_ticket(&user("Wir machen PROJ-2691 fertig"), Some("PROJ"), 2), "PROJ-2691");
    assert_eq!(find_ticket(&user("bitte ABC-123 anschauen"), None, 2), "ABC-123");
    assert_eq!(find_ticket(&[], None, 2), "");
    assert_eq!(find_ticket(&user("kein Ticket hier"), None, 2), "");
}

#[test]
fn technical_lookalikes_are_no_tickets() {
    let noise = "UTF-8, SHA-256, ISO-8601, RFC-2119, CVE-2021, AES-256, GPT-5, python-3, top-10";
    assert_eq!(find_ticket(&user(noise), Some("PROJ"), 2), "");
}

#[test]
fn the_configured_project_is_found_lowercase_and_after_ticket_with_a_bare_number() {
    assert_eq!(find_ticket(&user("schau in ticket/proj-2691"), Some("PROJ"), 2), "PROJ-2691");
    assert_eq!(find_ticket(&user("Ticket 2701 bitte"), Some("PROJ"), 2), "PROJ-2701");
    assert_eq!(find_ticket(&user("Issue #42 ist offen"), Some("PROJ"), 2), "PROJ-42");
    assert_eq!(find_ticket(&user("Ticket 2701 bitte"), None, 2), "");
}

#[test]
fn a_single_digit_key_needs_ticket_context() {
    assert_eq!(find_ticket(&user("Ticket PROJ-1 bitte"), None, 2), "PROJ-1");
    assert_eq!(find_ticket(&user("der Wert PROJ-1 steht da"), None, 2), "");
}

#[test]
fn the_first_typed_task_outweighs_later_mentions_and_ties_go_to_the_latest() {
    let turns = [t("user", "DEMO-3728 bitte umsetzen"), t("assistant", "ok"), t("user", "nebenbei DEMO-4062"), t("assistant", "DEMO-4062, verstanden")];
    assert_eq!(find_ticket(&turns, Some("DEMO"), 2), "DEMO-3728");
    assert_eq!(find_ticket(&[t("user", "erst ABC-11"), t("user", "jetzt ABC-22")], None, 2), "ABC-11");
    let later = [t("user", "los geht es"), t("user", "erst ABC-11"), t("user", "jetzt ABC-22")];
    assert_eq!(find_ticket(&later, None, 2), "ABC-22", "gleiches Gewicht: der zuletzt genannte");
    assert_eq!(find_ticket(&user("PROJ-2691 vs FOO-2692"), Some("PROJ"), 2), "PROJ-2691");
}

#[test]
fn what_only_the_agent_says_needs_several_answers() {
    let side = |n: usize| (0..n).map(|i| t("assistant", &format!("Antwort {i}: ABC-99 erledigt"))).collect::<Vec<_>>();
    assert_eq!(find_ticket(&side(1), None, 2), "");
    assert_eq!(find_ticket(&side(3), None, 2), "", "drei Antworten reichen nicht");
    assert_eq!(find_ticket(&side(4), None, 2), "ABC-99");
    let same_turn = vec![t("assistant", "ABC-99, ABC-99, ABC-99 und nochmal ABC-99")];
    assert_eq!(find_ticket(&same_turn, None, 2), "", "je Antwort zählt ein Key einmal");
    assert_eq!(find_ticket(&user("mach ABC-99"), None, 2), "ABC-99");
}

#[test]
fn an_answer_listing_many_tickets_is_an_overview_and_does_not_count() {
    // Gesehen am 09.11.2026: Auftrag DEMO-3728, die Antworten zählten Ticket-Bereiche
    // auf („257 Tickets (DEMO-1212 bis DEMO-3715)“), die Kachel zeigte DEMO-1212.
    let list = "257 Tickets (DEMO-1212 bis DEMO-3715), 100 Tickets (DEMO-716 bis DEMO-1211)";
    let mut turns = vec![t("user", "DEMO-3728 kannst du das umsetzen?")];
    turns.extend((0..6).map(|_| t("assistant", list)));
    assert_eq!(find_ticket(&turns, Some("DEMO"), 2), "DEMO-3728");
    let only_lists: Vec<Turn> = (0..6).map(|_| t("assistant", list)).collect();
    assert_eq!(find_ticket(&only_lists, Some("DEMO"), 2), "");
}

#[test]
fn a_bare_number_counts_only_when_typed_and_a_spoken_project_name_counts_too() {
    assert_eq!(find_ticket(&user("Kannst du mal DEMOPROJEKT 4112 für mich machen?"), Some("DEMO"), 2), "DEMO-4112");
    assert_eq!(find_ticket(&user("demo 4116 bitte"), Some("DEMO"), 2), "DEMO-4116");
    assert_eq!(find_ticket(&user("DEMOPROJEKT 4.1.0 ist raus"), Some("DEMO"), 2), "", "eine Version ist kein Ticket");
    let links: Vec<Turn> = (0..5).map(|_| t("assistant", "siehe Issue #24384 im Tracker")).collect();
    assert_eq!(find_ticket(&links, Some("DEMO"), 2), "", "Issue-Nummern in Antworten sind keine Tickets");
}

#[test]
fn no_key_is_cut_out_of_a_longer_code() {
    assert_eq!(find_ticket(&[t("user", "Dockle meldet CIS-DI-0006"), t("user", "CIS-DI-0006 behoben")], None, 2), "");
}

#[test]
fn turns_without_text_are_skipped() {
    assert_eq!(find_ticket(&[t("user", ""), t("assistant", ""), t("user", "ABC-123")], None, 2), "ABC-123");
}

#[test]
fn a_pr_is_found_by_keyword_or_url() {
    assert_eq!(find_pr(&user("Fix die Bugs aus PR #62"), 3), "62");
    assert_eq!(find_pr(&user("siehe https://github.com/acme/webapp/pull/128"), 3), "128");
    assert_eq!(find_pr(&user("pull request 903 reviewen"), 3), "903");
    assert_eq!(find_pr(&user("merge request 12 anschauen"), 3), "12");
    assert_eq!(find_pr(&user("nichts davon hier"), 3), "");
    assert_eq!(find_pr(&[], 3), "");
}

#[test]
fn a_bare_hash_needs_two_mentions() {
    let once = user("schau dir #62 an");
    assert_eq!(find_pr(&once, 3), "");
    assert_eq!(find_pr(&[once, user("#62 ist noch offen")].concat(), 3), "62");
    assert_eq!(find_pr(&user("schau dir PR #62 an"), 3), "62");
}

#[test]
fn issue_line_and_color_hashes_are_no_prs() {
    assert_eq!(find_pr(&[t("user", "Issue #42 offen"), t("user", "Issue #42 noch offen")], 3), "");
    assert_eq!(find_pr(&[t("user", "in Zeile #42"), t("user", "Zeile #42 nochmal")], 3), "");
    assert_eq!(find_pr(&[t("user", "Farbe #6289ab"), t("user", "wieder #6289ab")], 3), "");
}

#[test]
fn ticket_and_pr_can_both_apply() {
    let got = find_refs(&user("Bugs aus PR #62 zum Ticket PROJ-2651 fixen"), Some("PROJ"));
    assert_eq!(got, Refs { ticket: "PROJ-2651".into(), pr: "62".into(), ..Refs::default() });
    assert_eq!(find_refs(&user("nur reden"), Some("PROJ")), Refs::default());
}

fn write_transcript(projects: &std::path::Path, cwd: &str, sid: &str, turns: &[(&str, &str)]) -> std::path::PathBuf {
    let dir = projects.join(enc_cwd(cwd));
    std::fs::create_dir_all(&dir).unwrap();
    let body: String = turns
        .iter()
        .map(|(r, x)| json!({"type": r, "message": {"role": r, "content": if *r == "user" { json!(x) } else { json!([{"type": "text", "text": x}]) }}}).to_string() + "\n")
        .collect();
    let p = dir.join(format!("{sid}.jsonl"));
    std::fs::write(&p, body).unwrap();
    p
}

#[test]
fn the_transcript_is_found_directly_or_by_session_id_in_any_project() {
    let projects = tempfile::tempdir().unwrap();
    let p = write_transcript(projects.path(), r"C:\repo", "s1", &[("user", "hi")]);
    assert_eq!(transcript_path(projects.path(), "s1", Some(r"C:\repo")), Some(p.clone()));
    assert_eq!(transcript_path(projects.path(), "s1", Some(r"C:\repo.wt\x")), Some(p));
    assert_eq!(transcript_path(projects.path(), "fehlt", None), None);
    assert_eq!(transcript_path(projects.path(), "", None), None);
}

#[test]
fn refs_are_cached_by_size_and_found_values_survive_an_empty_rescan() {
    let projects = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let p = write_transcript(projects.path(), "C:/r", "s1", &[("user", "mach PROJ-7 und PR #5"), ("user", "PR #5 bitte")]);
    let r = ensure_refs(&mut RefScan::default(), projects.path(), cache.path(), "s1", Some("C:/r"), Some("PROJ"));
    assert_eq!(r, Refs { ticket: "PROJ-7".into(), pr: "5".into(), ..Refs::default() });
    assert_eq!(cached_refs(cache.path(), "s1", Some("PROJ")), r);
    std::fs::write(&p, json!({"type": "user", "message": {"content": "nichts mehr"}}).to_string()).unwrap();
    assert_eq!(ensure_refs(&mut RefScan::default(), projects.path(), cache.path(), "s1", Some("C:/r"), Some("PROJ")), r);
}

#[test]
fn cached_refs_of_an_older_calculation_or_another_project_do_not_count() {
    // Sonst hielte sich ein früher falsch geratenes Ticket für immer.
    let projects = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    write_transcript(projects.path(), "C:/r", "s1", &[("user", "nur reden")]);
    save_json(&cache.path().join("s1.json"), &json!({"refs_size": 1, "ticket": "DEMO-1212", "pr": "20068"})).unwrap();
    assert_eq!(cached_refs(cache.path(), "s1", Some("DEMO")), Refs::default());
    assert_eq!(ensure_refs(&mut RefScan::default(), projects.path(), cache.path(), "s1", Some("C:/r"), Some("DEMO")), Refs::default());
    write_transcript(projects.path(), "C:/r", "s2", &[("user", "Ticket 4116 bitte")]);
    assert_eq!(ensure_refs(&mut RefScan::default(), projects.path(), cache.path(), "s2", Some("C:/r"), Some("PROJ")).ticket, "PROJ-4116");
    assert_eq!(cached_refs(cache.path(), "s2", Some("DEMO")), Refs::default(), "anderes Projekt");
    assert_eq!(ensure_refs(&mut RefScan::default(), projects.path(), cache.path(), "s2", Some("C:/r"), Some("DEMO")).ticket, "DEMO-4116");
}

#[test]
fn injected_user_lines_are_no_typed_turns_but_pasted_text_blocks_are() {
    let lines = vec![
        json!({"type": "user", "isMeta": true, "message": {"content": "Base directory for this skill: DEMO-1"}}).to_string(),
        json!({"type": "user", "isCompactSummary": true, "message": {"content": "Summary: DEMO-2, DEMO-3"}}).to_string(),
        json!({"type": "user", "isSidechain": true, "message": {"content": "Subagent: DEMO-4"}}).to_string(),
        json!({"type": "user", "toolUseResult": {"stdout": "x"}, "message": {"content": "DEMO-5"}}).to_string(),
        json!({"type": "user", "message": {"content": [{"type": "tool_result", "content": "DEMO-6"}, {"type": "text", "text": "DEMO-7"}]}}).to_string(),
        json!({"type": "user", "message": {"content": [{"type": "text", "text": "DEMO-4116 bitte"}, {"type": "image", "source": {}}]}}).to_string(),
    ];
    assert_eq!(extract_turns(&lines), [t("user", "DEMO-4116 bitte")]);
}

#[test]
fn a_briefing_is_regenerated_only_on_growth_after_cooldown_or_language_change() {
    let projects = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    write_transcript(projects.path(), "C:/r", "s1", &[("user", "Baue das Deck neu"), ("assistant", "ok")]);
    let gates = SummaryGates::default();
    let plan = plan_summary(projects.path(), cache.path(), "s1", Some("C:/r"), "german", 1000.0, gates);
    let SummaryPlan::Generate { prompt, size, cached, .. } = plan else { panic!("ohne Cache muss erzeugt werden") };
    assert!(prompt.starts_with(briefing::instruction("german")) && prompt.ends_with("--- Chat ---\nUser: Baue das Deck neu\nAssistant: ok"));
    assert_eq!(cached, None);
    let answer = "Ziel: Deck neu bauen\nStand: Noch nichts.\nWartet auf dich: Tauri oder Electron?\nNächster Schritt: Du entscheidest.";
    let short = "Deck neu bauen\nWartet auf dich: Tauri oder Electron?";
    assert_eq!(finish_summary(cache.path(), "s1", Some(answer), size, "german", 1000.0, None).as_deref(), Some(short));
    let again = plan_summary(projects.path(), cache.path(), "s1", Some("C:/r"), "german", 5000.0, gates);
    assert_eq!(again, SummaryPlan::Cached(Some(short.into())));
    let (brief, ts) = cached_brief(cache.path(), "s1").unwrap();
    assert_eq!((brief.state.as_str(), brief.next.as_str(), ts), ("Noch nichts.", "Du entscheidest.", 1000.0));
    let english = plan_summary(projects.path(), cache.path(), "s1", Some("C:/r"), "english", 1001.0, gates);
    assert!(matches!(english, SummaryPlan::Generate { .. }));
    // Verfehlt die Antwort das Format oder scheitert der Aufruf, bleibt der alte Stand.
    assert_eq!(finish_summary(cache.path(), "s1", None, size, "english", 1001.0, Some("alt".into())).as_deref(), Some("alt"));
    assert_eq!(finish_summary(cache.path(), "s1", Some("Es geht ums Deck."), size, "english", 1001.0, Some("alt".into())).as_deref(), Some("alt"));
    assert_eq!(cached_summary(cache.path(), "s1").as_deref(), Some(short));
}

#[test]
fn a_grown_transcript_updates_the_previous_briefing_and_an_old_one_line_summary_is_replaced() {
    let projects = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let p = write_transcript(projects.path(), "C:/r", "s1", &[("user", "Baue das Deck neu"), ("assistant", "ok")]);
    // Ein Cache aus der Zeit der Ein-Satz-Zusammenfassung: gleiche Größe, trotzdem neu.
    let size = std::fs::metadata(&p).unwrap().len();
    save_json(&cache.path().join("s1.json"), &json!({"summary": "Deck neu bauen", "size": size, "ts": 900.0, "lang": "german"})).unwrap();
    let gates = SummaryGates::default();
    let plan = plan_summary(projects.path(), cache.path(), "s1", Some("C:/r"), "german", 1000.0, gates);
    let SummaryPlan::Generate { prompt, size, cached, .. } = plan else { panic!("altes Format muss neu erzeugt werden") };
    assert!(!prompt.contains("Bisheriges Lagebild"));
    finish_summary(cache.path(), "s1", Some("Ziel: Deck neu bauen\nStand: Plan steht.\nWartet auf dich: nichts\nNächster Schritt: Agent baut."), size, "german", 1000.0, cached);
    // Der Verlauf wächst: das bisherige Lagebild geht mit in den Prompt.
    let more: Vec<(&str, &str)> = std::iter::repeat_n(("user", "weiter so, das sieht gut aus"), 12).collect();
    let mut turns = vec![("user", "Baue das Deck neu"), ("assistant", "ok")];
    turns.extend(more);
    write_transcript(projects.path(), "C:/r", "s1", &turns);
    let plan = plan_summary(projects.path(), cache.path(), "s1", Some("C:/r"), "german", 1010.0, gates);
    assert_eq!(plan, SummaryPlan::Cached(Some("Deck neu bauen".into())), "gewachsen, aber der letzte Lauf ist zu frisch");
    let SummaryPlan::Generate { prompt, .. } = plan_summary(projects.path(), cache.path(), "s1", Some("C:/r"), "german", 1100.0, gates) else {
        panic!("gewachsen und abgekühlt")
    };
    assert!(prompt.contains("Bisheriges Lagebild:\nZiel: Deck neu bauen\nStand: Plan steht.\nWartet auf dich: nichts\nNächster Schritt: Agent baut.\n\n--- Chat ---"));
}

#[test]
fn the_model_answer_becomes_four_fields_whatever_decoration_it_adds() {
    let b = briefing::parse("Hier das Lagebild:\n**Ziel:** Login reparieren\n- Stand: Fix gebaut,\n  Tests grün.\nWartet auf dich: Nichts.\nNaechster Schritt: PR öffnen").unwrap();
    assert_eq!((b.goal.as_str(), b.state.as_str(), b.next.as_str()), ("Login reparieren", "Fix gebaut, Tests grün.", "PR öffnen"));
    assert!(!b.waits());
    assert_eq!(b.short("german"), "Login reparieren");
    let e = briefing::parse("Goal: fix login\nStatus: done, tests pass\nWaiting on you: merge or wait for review?\nNext step: you decide").unwrap();
    assert_eq!(e.short("english"), "fix login\nWaiting on you: merge or wait for review?");
    assert_eq!(briefing::parse("Es geht um den Login."), None, "ohne Etiketten kein Lagebild");
    assert_eq!(briefing::parse("Ziel: nur das"), None, "ohne Stand kein Lagebild");
}

#[test]
fn the_digest_keeps_every_typed_message_the_latest_answers_and_the_recent_tool_calls() {
    let user = |t: &str| json!({"type": "user", "message": {"content": t}});
    let agent = |t: &str, tools: &[(&str, serde_json::Value)]| {
        let mut blocks = vec![json!({"type": "text", "text": t})];
        blocks.extend(tools.iter().map(|(n, i)| json!({"type": "tool_use", "name": n, "input": i})));
        json!({"type": "assistant", "message": {"content": blocks}})
    };
    assert_eq!(briefing::build_digest(&[], 24_000), "");
    let records = vec![
        user("Reparier den Login"),
        agent("Ich schaue nach.", &[("Read", json!({"file_path": r"C:\\r\\src\\login.rs"})), ("Bash", json!({"command": "cargo test\n--all", "description": "Tests laufen lassen"}))]),
        json!({"type": "user", "message": {"content": [{"type": "tool_result", "content": "ok"}]}}),
        json!({"type": "assistant", "isSidechain": true, "message": {"content": [{"type": "text", "text": "Subagent"}]}}),
        agent("Gefunden und gefixt.", &[("Edit", json!({"file_path": "src/login.rs"}))]),
        user("Danke, bitte committen"),
    ];
    let d = briefing::build_digest(&records, 24_000);
    assert_eq!(
        d.lines().collect::<Vec<_>>(),
        [
            "User: Reparier den Login",
            "Assistant: Ich schaue nach.",
            "Tools: Read login.rs; Bash Tests laufen lassen",
            "Assistant: Gefunden und gefixt.",
            "Tools: Edit login.rs",
            "User: Danke, bitte committen",
        ]
    );
    // Wird es eng, bleiben die erste Nachricht und das Ende; dazwischen steht die Lücke.
    let tight = briefing::build_digest(&records, 80);
    assert_eq!(tight.lines().collect::<Vec<_>>(), ["User: Reparier den Login", "…", "Tools: Edit login.rs", "User: Danke, bitte committen"]);
}

#[test]
fn a_failed_run_rests_the_session_twice_as_long_each_time_and_at_most_an_hour() {
    let projects = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    write_transcript(projects.path(), "C:/r", "s1", &[("user", "Baue das Deck neu"), ("assistant", "ok")]);
    let plan = |now: f64| plan_summary(projects.path(), cache.path(), "s1", Some("C:/r"), "german", now, SummaryGates::default());
    let fail = |output: Option<&str>, now: f64| finish_summary(cache.path(), "s1", output, 0, "german", now, None);
    assert!(matches!(plan(1000.0), SummaryPlan::Generate { .. }));

    fail(None, 1000.0);
    assert_eq!(plan(1059.0), SummaryPlan::Cached(None), "auch ohne alten Wert wird gewartet");
    assert!(matches!(plan(1060.0), SummaryPlan::Generate { .. }));
    fail(Some("Es geht ums Deck."), 1060.0);
    assert_eq!(plan(1179.0), SummaryPlan::Cached(None), "eine Antwort im falschen Format zählt wie ein Fehlschlag");
    assert!(matches!(plan(1180.0), SummaryPlan::Generate { .. }));
    for _ in 0..20 {
        fail(None, 2000.0);
    }
    assert_eq!(plan(5599.0), SummaryPlan::Cached(None));
    assert!(matches!(plan(5600.0), SummaryPlan::Generate { .. }));

    // Ein gelungener Lauf räumt auf: der nächste Fehlschlag wartet wieder nur kurz.
    let answer = "Ziel: Deck neu bauen\nStand: Noch nichts.\nWartet auf dich: nichts\nNächster Schritt: Agent baut.";
    assert!(finish_summary(cache.path(), "s1", Some(answer), 0, "german", 6000.0, None).is_some());
    let english = |now: f64| plan_summary(projects.path(), cache.path(), "s1", Some("C:/r"), "english", now, SummaryGates::default());
    assert!(matches!(english(6001.0), SummaryPlan::Generate { .. }));
    finish_summary(cache.path(), "s1", None, 0, "english", 6001.0, None);
    assert!(matches!(english(6060.0), SummaryPlan::Cached(Some(_))));
    assert!(matches!(english(6061.0), SummaryPlan::Generate { .. }));
}
