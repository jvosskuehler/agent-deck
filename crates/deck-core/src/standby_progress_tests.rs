use serde_json::json;

use super::*;

fn plan(weights: &[f64], done: usize) -> Progress {
    let steps = weights
        .iter()
        .enumerate()
        .map(|(i, w)| Step { name: format!("Schritt {}", i + 1), weight: *w, done: i < done, done_at: (i < done).then_some(1500.0) })
        .collect();
    Progress { started: 1000.0, updated: 1500.0, steps, current: None }
}

fn states(p: &Progress) -> Vec<String> {
    view(p, 1600.0, false).0.segments.into_iter().map(|s| s.state).collect()
}

#[test]
fn the_raw_bar_is_the_weight_of_the_finished_steps() {
    assert_eq!(raw_percent(&plan(&[1.0, 1.0, 2.0], 0)), 0.0);
    assert_eq!(raw_percent(&plan(&[1.0, 1.0, 2.0], 2)), 50.0);
    assert_eq!(raw_percent(&plan(&[0.1, 0.2, 0.3], 3)), 100.0, "alles erledigt ist genau 100, ohne Rundungsrest");
}

#[test]
fn the_shown_percent_follows_the_measured_line_because_the_raw_bar_runs_ahead() {
    assert!((corrected_percent(50.0) - 43.2).abs() < 1e-9);
    assert!((corrected_percent(80.0) - 63.6).abs() < 1e-9);
    assert!(corrected_percent(90.0) < 90.0);
}

#[test]
fn while_steps_are_open_the_shown_percent_stays_between_1_and_99() {
    assert!(corrected_percent(99.999) < 99.0);
    assert!((1.0..=99.0).contains(&corrected_percent(0.0001)));
    // Die Grenzen halten auch, wenn die Messgerade einmal steiler wird.
    for raw in [0.5, 10.0, 99.9] {
        assert!((1.0..=99.0).contains(&corrected_percent(raw)), "{raw}");
    }
}

#[test]
fn with_nothing_done_the_bar_is_empty_and_no_rest_time_is_guessed() {
    let (v, stripe) = view(&plan(&[1.0, 3.0], 0), 4600.0, false);
    assert_eq!(corrected_percent(0.0), 0.0);
    assert_eq!((stripe, v.percent.as_str(), v.rest.as_str()), (0, "0 %", ""));
    assert_eq!((v.step.as_str(), v.count.as_str()), ("Schritt 1", "Schritt 1 von 2"));
}

#[test]
fn with_everything_done_the_bar_is_full_and_names_no_step() {
    let (v, stripe) = view(&plan(&[1.0, 3.0], 2), 4600.0, false);
    assert_eq!(corrected_percent(100.0), 100.0);
    assert_eq!((stripe, v.percent.as_str(), v.rest.as_str(), v.step.as_str(), v.count.as_str()), (100, "100 %", "", "", "fertig"));
    assert_eq!(view(&plan(&[1.0], 1), 4600.0, true).0.count, "done");
    assert_eq!(states(&plan(&[1.0, 3.0], 2)), ["done", "done"]);
}

#[test]
fn the_rest_time_comes_from_the_pace_so_far() {
    // 1 von 4 gleichen Schritten: roh 25, berichtigt 26,2. Nach 600 s bleiben
    // 600 × 73,8 / 26,2 = 1690 s, also 28 Minuten.
    let p = plan(&[1.0, 1.0, 1.0, 1.0], 1);
    let (v, stripe) = view(&p, 1600.0, false);
    assert_eq!((stripe, v.percent.as_str(), v.rest.as_str()), (26, "etwa 26 %", "noch etwa 28 min"));
    assert_eq!(view(&p, 1030.0, false).0.rest, "noch etwa 1 min", "nie „0 min“");
}

#[test]
fn above_90_minutes_the_rest_time_is_given_in_hours() {
    let p = plan(&[1.0, 1.0, 1.0, 1.0], 1);
    // 90 min: 5400 s Rest = 1917 s vergangen.
    assert_eq!(view(&p, 1000.0 + 1917.0, false).0.rest, "noch etwa 90 min");
    assert_eq!(view(&p, 1000.0 + 3600.0, false).0.rest, "noch etwa 3 Std.");
    assert_eq!(view(&p, 1000.0 + 3600.0, true).0.rest, "about 3 h left");
}

#[test]
fn without_a_start_time_no_rest_time_is_guessed() {
    let mut p = plan(&[1.0, 1.0], 1);
    p.started = 0.0;
    assert_eq!(view(&p, 5000.0, false).0.rest, "");
    p.started = 9000.0;
    assert_eq!(view(&p, 5000.0, false).0.rest, "", "Beginn in der Zukunft");
}

#[test]
fn the_current_step_is_the_named_one_while_open_else_the_first_open_one() {
    let mut p = plan(&[1.0, 1.0, 1.0, 1.0], 1);
    assert_eq!(states(&p), ["done", "current", "open", "open"]);
    p.current = Some(3);
    assert_eq!(states(&p), ["done", "open", "open", "current"]);
    let v = view(&p, 1600.0, false).0;
    assert_eq!((v.step.as_str(), v.count.as_str()), ("Schritt 4", "Schritt 4 von 4"));
    p.current = Some(0);
    assert_eq!(states(&p), ["done", "current", "open", "open"], "ein erledigter Schritt ist nie der aktuelle");
    p.current = Some(9);
    assert_eq!(current_step(&p), Some(1));
}

#[test]
fn a_segment_is_as_wide_as_its_weight_and_never_vanishes() {
    let shares: Vec<u32> = view(&plan(&[2.0, 0.5, 0.001], 0), 1600.0, false).0.segments.iter().map(|s| s.share).collect();
    assert_eq!(shares, [200, 50, 1]);
}

#[test]
fn the_texts_exist_in_both_languages() {
    let p = plan(&[1.0, 1.0, 1.0, 1.0], 1);
    let (de, en) = (view(&p, 1600.0, false).0, view(&p, 1600.0, true).0);
    assert_eq!((de.percent.as_str(), de.count.as_str(), de.rest.as_str()), ("etwa 26 %", "Schritt 2 von 4", "noch etwa 28 min"));
    assert_eq!((en.percent.as_str(), en.count.as_str(), en.rest.as_str()), ("about 26 %", "step 2 of 4", "about 28 min left"));
    assert_eq!(de.segments, en.segments);
}

#[test]
fn the_file_survives_a_round_trip() {
    let mut p = plan(&[2.0, 1.0], 1);
    p.current = Some(1);
    assert_eq!(parse(&to_json(&p)), Some(p.clone()));
    assert_eq!(to_json(&p)["steps"][1], json!({"name": "Schritt 2", "weight": 1.0, "done": false, "done_at": null}));
}

#[test]
fn a_field_with_the_wrong_type_counts_as_missing() {
    let p = parse(&json!({"started": "gestern", "steps": [{"name": 5, "weight": "viel", "done": "ja"}, {"name": " b ", "weight": -2, "done": true, "done_at": 7}], "current": 5})).unwrap();
    assert_eq!((p.started, p.updated, p.current), (0.0, 0.0, None));
    assert_eq!(p.steps[0], Step { name: String::new(), weight: 1.0, done: false, done_at: None });
    assert_eq!(p.steps[1], Step { name: "b".into(), weight: 1.0, done: true, done_at: Some(7.0) });
}

#[test]
fn a_file_without_usable_steps_is_no_plan() {
    for v in [json!({}), json!([1]), json!({"steps": []}), json!({"steps": "x"}), json!({"steps": [{"name": "a"}, 3]})] {
        assert_eq!(parse(&v), None, "{v}");
    }
}
