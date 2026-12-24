use super::*;

fn line_facts(line: &str, prefix: &str) -> Option<LineFacts> {
    read_line(line, prefix, &TicketRules::default())
}
use crate::costs::price::HAIKU_LONG;

/// Eine Antwortzeile; `tool` = Eingabe eines Werkzeugaufrufs (JSON-Text) oder leer.
pub(crate) fn reply(id: &str, ts: &str, model: &str, tool: &str) -> String {
    let content = if tool.is_empty() {
        r#"[{"type":"text","text":"x"}]"#.to_string()
    } else {
        format!(r#"[{{"type":"tool_use","name":"Bash","input":{tool}}}]"#)
    };
    format!(
        r#"{{"type":"assistant","timestamp":"{ts}","cwd":"C:\\Users\\J\\src\\shop","gitBranch":"main","message":{{"id":"{id}","model":"{model}","content":{content},"usage":{{"input_tokens":1000,"output_tokens":1000,"cache_creation_input_tokens":3000,"cache_read_input_tokens":1000000,"cache_creation":{{"ephemeral_1h_input_tokens":1000,"ephemeral_5m_input_tokens":2000}},"speed":"standard"}}}}}}"#
    )
}

const TS: &str = "2026-11-16T08:00:00Z";
const OPUS: &str = "claude-opus-5-5";

fn hits(line: &str, prefix: &str) -> Vec<String> {
    line_facts(line, prefix).unwrap().hits
}

#[test]
fn opus_costs_follow_the_published_prices_in_opus_input_tokens() {
    let mix = line_facts(&reply("m", TS, OPUS, ""), "").unwrap().reply.unwrap().mix;
    // Input 1×, Output 5×, Cache schreiben 5 Min. 1,25× und 1 Std. 2×, Cache lesen 0,05×.
    assert_eq!(mix.input, 1000.0);
    assert_eq!(mix.output, 5000.0);
    assert_eq!(mix.write, 2000.0 * 1.25 + 1000.0 * 2.0);
    assert!((mix.read - 50_000.0).abs() < 1e-6, "Cache lesen kostet bei Opus 5.5 nur 0,05×: {}", mix.read);
}

#[test]
fn fable_counts_twice_opus_and_reads_its_cache_at_a_fortieth() {
    let mix = line_facts(&reply("m", TS, "claude-fable-5-2", ""), "").unwrap().reply.unwrap().mix;
    assert_eq!(mix.input, 2000.0);
    assert_eq!(mix.output, 10_000.0);
    assert!((mix.read - 50_000.0).abs() < 1e-6, "0,20 $ je Mio. wie Opus: {}", mix.read);
}

#[test]
fn haiku_with_a_long_prompt_costs_five_times_more() {
    let short = price_for("claude-haiku-5-5", 90_000, None).unwrap();
    let long = price_for("claude-haiku-5-5", 120_000, Some("standard")).unwrap();
    assert_eq!(long, HAIKU_LONG);
    assert_eq!(long.input, short.input * 5.0);
}

#[test]
fn unknown_models_and_fast_mode_are_not_priced_but_reported() {
    assert_eq!(price_for(OPUS, 10, Some("fast")), None);
    let f = line_facts(&reply("m", TS, "claude-neu-9", ""), "").unwrap();
    assert_eq!(f.reply, None);
    assert_eq!(f.unpriced.as_deref(), Some("claude-neu-9"));
}

#[test]
fn a_worktree_of_the_ticket_dialog_names_its_ticket() {
    let deck = reply("m", TS, OPUS, r#"{"command":"cd C:/src/shop.wt/abc-123 && cargo test"}"#);
    assert_eq!(hits(&deck, ""), ["ABC-123"]);
    let branch = reply("m", TS, OPUS, "").replace(r#""gitBranch":"main""#, r#""gitBranch":"ticket/abc-123""#);
    assert_eq!(hits(&branch, ""), ["ABC-123"], "der Branch des Dialogs nennt dasselbe Ticket");
}

#[test]
fn a_hub_worktree_names_its_number_with_or_without_a_project() {
    let one = reply("m", TS, OPUS, r#"{"command":"cd C:\\Repos\\wt\\4258-api && dotnet test"}"#);
    assert_eq!(hits(&one, "DEMO"), ["DEMO-4258"]);
    assert_eq!(hits(&one, ""), ["4258"], "ohne Projekt die bloße Nummer, kein ausgedachter Key");
    let cwd = reply("m", TS, OPUS, "").replace(r#"src\\shop"#, r#"Repos\\wt\\4258-api"#);
    assert_eq!(hits(&cwd, "DEMO"), ["DEMO-4258"], "auch über den Ordner der Sitzung");
}

#[test]
fn an_overview_call_names_no_ticket() {
    let overview = reply("m", TS, OPUS, r#"{"command":"ls wt/4258-api wt/4259-api wt/4260-api wt/4261-ui"}"#);
    assert!(hits(&overview, "DEMO").is_empty());
    let three = reply("m", TS, OPUS, r#"{"command":"diff wt/4258-api/a wt/4259-api/a"}"#);
    assert_eq!(hits(&three, "DEMO"), ["DEMO-4258", "DEMO-4259"]);
}

#[test]
fn paths_in_tool_results_and_prose_do_not_count() {
    let user = r#"{"type":"user","timestamp":"2026-11-16T08:00:00Z","message":{"content":[{"type":"tool_result","content":"wt/4258-api\nwt/4259-api"}]}}"#;
    assert!(line_facts(user, "DEMO").unwrap().hits.is_empty());
    let prose = reply("m", TS, OPUS, "").replace(r#""text":"x""#, r#""text":"siehe wt/4258-api""#);
    assert!(hits(&prose, "DEMO").is_empty());
}

#[test]
fn a_branch_with_a_ticket_key_names_the_ticket() {
    let l = reply("m", TS, OPUS, "").replace(r#""gitBranch":"main""#, r#""gitBranch":"fix/DEMO-4189-sync""#);
    assert_eq!(hits(&l, "DEMO"), ["DEMO-4189"]);
    let plain = reply("m", TS, OPUS, "").replace(r#""gitBranch":"main""#, r#""gitBranch":"hotfix/login-2""#);
    assert!(hits(&plain, "").is_empty());
}

#[test]
fn lines_without_reply_or_path_are_skipped_cheaply() {
    assert_eq!(line_facts(r#"{"type":"user","timestamp":"2026-11-16T08:00:00Z","message":{"content":"hallo"}}"#, ""), None);
    assert_eq!(line_facts("kaputt", ""), None);
}

#[test]
fn words_around_a_path_do_not_hide_it() {
    let t = tickets_in_text(r#"git -C "C:\Users\A B\src\shop.wt\abc-12" status; echo ok"#, "");
    assert_eq!(t.into_iter().collect::<Vec<_>>(), ["ABC-12"]);
    assert!(tickets_in_text("kein Pfad hier", "").is_empty());
}
