use super::*;
use crate::{DEFAULT_TEMPLATE, coverage::sample};
use serde_json::{Value, json};

fn layout() -> Template {
    Template::parse(DEFAULT_TEMPLATE).unwrap()
}

#[test]
fn both_formats_preserve_failure_retry_and_cleanup() {
    let (mut meta, plan, mut run) = sample();
    meta.output_depth = 1;
    run.state = "interrupted".into();
    run.unknown.push("new-native-test".into());
    let row = &mut run.results[0];
    row.outcome = Outcome::Failed;
    row.reason = "The viewer changed a name".into();
    let mut failure = row.attempts[0].clone();
    failure.outcome = Outcome::Failed;
    failure.cleanup = Some(Outcome::Incomplete);
    failure.checks[0].actual = Some(json!(204));
    failure.checks[0].outcome = Outcome::Failed;
    row.attempts[0].attempt = 2;
    row.attempts.insert(0, failure);
    let template = layout();
    let output = render(&meta, &plan, &run, &template).unwrap();
    assert_eq!(
        output.files(),
        render(&meta, &plan, &run, &template).unwrap().files()
    );
    assert_eq!(output.counts.attempts, 2);
    assert_eq!(output.counts.failed, 1);
    for doc in [
        &output.summary_md,
        &output.summary_html,
        &output.report_md,
        &output.report_html,
    ] {
        for field in [
            "interrupted",
            "Required evidence gaps · 1 of 1",
            "The viewer changed a name",
            "new-native-test",
            "refusal r3",
            "viewer",
            "b3",
        ] {
            assert!(doc.contains(field), "missing {field}");
        }
        assert!(doc.find("Required evidence gaps") < doc.find("Coverage"));
        let total = doc.find("Total").unwrap();
        assert!(doc.find("Required evidence gaps").unwrap() < total);
        assert!(total < doc.find("Missing or failed evidence").unwrap());
    }
    for doc in [&output.report_md, &output.report_html] {
        for field in [
            "First failure",
            "equals 403",
            "204",
            "Incomplete",
            "../tmp/a%20%231.xml",
            "case-1",
        ] {
            assert!(doc.contains(field), "missing {field}");
        }
        assert!(doc.find("First failure") < doc.rfind("Passed"));
    }
    assert!(output.summary_md.contains("](report.md#case-1)"));
    assert!(
        output
            .summary_md
            .contains("| Total | 1 | 0 | 1 | 0 | 0 | 0 | 0 |")
    );
    assert_eq!(
        output
            .report_md
            .matches("| Attempt | Step | Check |")
            .count(),
        1
    );
    assert!(output.report_md.contains("2 · Native 1"));
    assert!(output.summary_html.contains("href=\"report.html#case-1\""));
}

#[test]
fn distinguish_unknown_native_start_from_skip_and_pending_manual_work() {
    let (meta, plan, mut run) = sample();
    for (native, label) in [
        (None, "Start unknown"),
        (Some(Outcome::Skipped), "Did not start"),
        (None, "Manual check due"),
    ] {
        let row = &mut run.results[0];
        let attempt = &mut row.attempts[0];
        attempt.started = false;
        attempt.native_outcome = native;
        attempt.outcome = native.unwrap_or(Outcome::Unverified);
        attempt.checks[0].outcome = Outcome::Unverified;
        attempt.checks[0].actual = None;
        row.outcome = attempt.outcome;
        if label == "Manual check due" {
            row.native_id.clear();
            attempt.checks[0].manual_by = "Owner".into();
        }
        let output = render(&meta, &plan, &run, &layout()).unwrap();
        for report in [&output.report_md, &output.report_html] {
            assert!(report.contains(label), "Missing {label}");
        }
    }
}

#[test]
fn large_lists_keep_each_link_and_put_failures_before_unverified_assignments() {
    let (mut meta, plan, mut run) = sample();
    meta.omissions = (0..24).map(|i| format!("Excluded area {i}")).collect();
    run.results = (1..=24)
        .map(|i| {
            let mut row = run.results[0].clone();
            row.target = format!("worker-{i}");
            row.outcome = if i == 24 {
                Outcome::Failed
            } else {
                Outcome::Unverified
            };
            row.reason = format!("Reason on worker {i}");
            row
        })
        .collect();
    let output = render(&meta, &plan, &run, &layout()).unwrap();
    for doc in [
        &output.summary_md,
        &output.summary_html,
        &output.report_md,
        &output.report_html,
    ] {
        assert!(doc.contains("<details><summary>Other gaps · 24</summary>"));
        assert!(doc.contains("Each required obligation counts once"));
        assert!(doc.contains("Reasons for missing or failed evidence · 24"));
        assert!(doc.contains("Excluded area 23"));
        assert!(doc.contains("Unverified assignments · 23"));
        assert_eq!(
            doc.matches("<details>").count(),
            doc.matches("</details>").count()
        );
        assert!(!doc.contains("<summary>Failed assignments"));
        let start = doc.find("Assignments that need attention").unwrap();
        let index = &doc[start..];
        assert!(index.find("#case-24").unwrap() < index.find("#case-1").unwrap());
        assert_eq!(index.matches("#case-").count(), 24);
    }
}

#[test]
fn null_manual_observation_and_missing_observation_are_distinct() {
    let (meta, mut plan, mut run) = sample();
    plan.cases[0].steps[0].checks[0].manual_by = "Editor".into();
    let check = &mut run.results[0].attempts[0].checks[0];
    check.expected = Some(Value::Null);
    check.actual = Some(Value::Null);
    check.manual_by = "Editor".into();
    check.manual = Some(serde_json::from_value(json!({
        "case_id":"refusal","revision":3,"variant_id":"viewer","target":"local","attempt":1,"check_id":"status",
        "observer":"Ari", "time":"2026-06-01T12:00:00Z","action":"Read status","actual":null,"evidence":"proof.png"
    })).unwrap());
    let output = render(&meta, &plan, &run, &layout()).unwrap();
    for doc in [&output.report_md, &output.report_html] {
        for field in ["Ari", "Read status", "12:00:00", "equals null", "proof.png"] {
            assert!(doc.contains(field));
        }
    }
    assert!(!output.report_md.contains("](proof.png)"));
    assert!(!output.report_html.contains("href=\"proof.png\""));
    run.results[0].attempts[0].checks[0].actual = None;
    let output = render(&meta, &plan, &run, &layout()).unwrap();
    assert!(output.report_md.contains("equals null | Not recorded"));
    assert_eq!(output.counts.required_gaps, 1);
}

#[test]
fn templates_and_untrusted_data_cannot_insert_active_content() {
    let (mut meta, plan, mut run) = sample();
    meta.product = "</title><script>alert(1)</script>".into();
    meta.theme = "x\" onload=\"alert(1)".into();
    meta.unavailable.push("missing.png".into());
    let mut template = layout();
    template.report.title = "<img src='x'>".into();
    template.links.evidence = "[fake](javascript:steal)".into();
    let attempt = &mut run.results[0].attempts[0];
    attempt.evidence = vec![
        "../secret".into(),
        "javascript:steal".into(),
        "missing.png".into(),
    ];
    attempt.checks[0].actual = Some(json!("</td></tr><script>steal()</script>"));
    let output = render(&meta, &plan, &run, &template).unwrap();
    let html = &output.report_html;
    assert!(html.contains("default-src 'none'") && html.contains("&lt;script&gt;"));
    for item in [
        "<img",
        "<script",
        "\" onload=\"",
        "href=\"javascript:",
        "href=\"../",
        "href=\"missing.png",
    ] {
        assert!(!html.contains(item), "unsafe HTML {item}");
    }
    assert!(output.report_md.contains("Unavailable · missing.png"));
    assert!(!output.report_md.contains("](javascript:"));
    assert_eq!(output.counts.passed, 1);
}

#[test]
fn empty_selection_and_all_six_offline_palettes() {
    let (mut meta, mut plan, mut run) = sample();
    plan.selected.clear();
    run.results.clear();
    for name in [
        "material-light",
        "material-dark",
        "monokai-light",
        "monokai-dark",
        "solarized-light",
        "solarized-dark",
    ] {
        meta.theme = name.into();
        let output = render(&meta, &plan, &run, &layout()).unwrap();
        assert_eq!(output.counts.passed, 0);
        assert!(
            output
                .summary_html
                .contains(&format!("data-theme=\"{name}\""))
        );
        assert!(output.summary_html.contains("No test passed."));
        assert!(output.report_md.contains("was omitted"));
        assert!(output.log_md.contains("No events were recorded."));
    }
}

#[test]
fn property_trials_need_the_configured_generator() {
    let (meta, mut plan, mut run) = sample();
    plan.cases[0].method = "property".into();
    plan.cases[0].implementation = "direct".into();
    plan.cases[0].parameters = serde_json::from_value(json!({
        "domain":"positive integers","generator":"bounded_int","rule":"x > 0",
        "trials":10,"replay":"seed 3"
    }))
    .unwrap();
    for (generator, actual, expected) in [
        ("fixed", 10, "Unknown"),
        ("bounded_int", 0, "0"),
        ("bounded_int", 10, "10"),
    ] {
        let attempt = &mut run.results[0].attempts[0];
        attempt.trials = if generator == "fixed" { 0 } else { actual };
        attempt.checks[0].expected = Some(plan.cases[0].generation_expectation());
        attempt.checks[0].actual = Some(json!({
            "generator":generator,"actual":actual,"replay":"seed 3"
        }));
        let output = render(&meta, &plan, &run, &layout()).unwrap();
        assert!(
            output
                .summary_md
                .contains(&format!("| 1 | 1 | {expected} | 1 |"))
        );
        assert!(output.report_html.contains("positive integers"));
        assert!(
            output
                .report_html
                .contains(&format!("data-label=\"Trials\">{expected}</td>"))
        );
    }
    let attempt = &mut run.results[0].attempts[0];
    attempt.trials = 0;
    attempt.checks[0].manual_by = "reviewer".into();
    let output = render(&meta, &plan, &run, &layout()).unwrap();
    assert!(output.summary_md.contains("| 1 | 1 | Unknown | 1 |"));
}

#[test]
fn pairwise_coverage_uses_one_denominator_and_separate_targets() {
    let (meta, mut plan, mut run) = sample();
    let case = &mut plan.cases[0];
    case.method = "pairwise".into();
    case.implementation = "service".into();
    case.parameters = serde_json::from_value(json!({
        "selection":"sample","factors":{"role":["viewer","editor"],"name":["long","short"]},
        "constraints":[{"role":"editor","name":"long"}],"required":[]
    }))
    .unwrap();
    case.variants = serde_json::from_value(json!([
        {"id":"viewer","inputs":{"role":"viewer","name":"long"}},
        {"id":"editor","inputs":{"role":"editor","name":"short"}}
    ]))
    .unwrap();
    let mut remote = plan.targets[0].clone();
    remote.id = "second".into();
    plan.targets.push(remote);
    let mut other = run.results[0].clone();
    other.target = "second".into();
    other.attempts[0].checks[0].actual = None;
    other.attempts[0].checks[0].outcome = Outcome::Unverified;
    other.outcome = Outcome::Unverified;
    run.results.push(other);
    let mut retry = run.results[0].attempts[0].clone();
    retry.attempt = 2;
    run.results[0].attempts.push(retry);
    let output = render(&meta, &plan, &run, &layout()).unwrap();
    for doc in [&output.summary_md, &output.report_md] {
        assert!(doc.contains("| local | sample | 3 | 2 | 1 |"));
        assert!(doc.contains("| second | sample | 3 | 2 | 0 |"));
    }
    plan.cases[0].parameters.clear();
    let output = render(&meta, &plan, &run, &layout()).unwrap();
    assert!(output.report_html.contains("Unverified ·"));
}

#[test]
fn a_custom_layout_preserves_frozen_inputs_without_runner_secrets() {
    let (meta, mut plan, mut run) = sample();
    plan.cases[0]
        .fixtures
        .insert("policy".into(), "version-5".into());
    plan.cases[0]
        .rules
        .insert("refusal".into(), "version-7".into());
    plan.profiles[0]
        .env
        .insert("TEST_VARIABLE".into(), "sensitive-placeholder".into());
    run.events.push(serde_json::from_value(json!({
        "source":"local","time":"2026-06-01T12:30:00Z","sequence":1,"attempt":1,
        "case_id":"refusal","variant_id":"viewer","step_id":"save","event":"Local event only","evidence":""
    })).unwrap());
    let mut template = layout();
    template.report.columns.clear();
    template.revision = 9;
    let output = render(&meta, &plan, &run, &template).unwrap();
    for doc in [&output.report_md, &output.report_html] {
        for field in [
            "r9 · schema 1",
            "version-5",
            "version-7",
            "pytest",
            "Native ID",
            "12:30:00",
        ] {
            assert!(doc.contains(field));
        }
        assert!(!doc.contains("Local event only"));
        assert!(!doc.contains("sensitive-placeholder"));
    }
    assert!(output.log_md.contains("Local event only"));
}

#[test]
fn an_accepted_editor_pass_cannot_replace_a_removed_viewer_variant() {
    let (mut meta, mut plan, mut run) = sample();
    let case = &mut plan.cases[0];
    case.variants[0].id = "editor".into();
    case.revision += 1;
    case.obligation_ids.push("editor".into());
    meta.accepted.insert(case.id.clone(), case.revision);
    meta.required_obligations.push("editor".into());
    meta.required_links.insert(
        "editor".into(),
        crate::RequiredLink {
            case_id: case.id.clone(),
            revision: case.revision,
            variant_ids: vec!["editor".into()],
            check_ids: vec!["status".into()],
        },
    );
    plan.selected[0].variant_id = "editor".into();
    plan.bindings[0].variant_id = "editor".into();
    plan.bindings[0].revision = case.revision;
    run.results[0].variant_id = "editor".into();
    run.results[0].revision = case.revision;
    let output = render(&meta, &plan, &run, &layout()).unwrap();
    assert_eq!((output.counts.passed, output.counts.required_gaps), (1, 1));
    for doc in [&output.report_html, &output.report_md] {
        assert!(doc.contains("lacks required variant viewer"));
        assert!(doc.contains("Matched"));
        assert!(doc.contains("refusal r3") && doc.contains("refusal r4"));
    }
}

#[test]
fn release_credit_requires_the_original_scope_variant_and_behavior_check() {
    for change in [
        "missing",
        "stale",
        "optional variant",
        "optional check",
        "removed check",
        "cleanup",
        "scope",
    ] {
        let (mut meta, mut plan, run) = sample();
        match change {
            "missing" => meta.required_links.clear(),
            "stale" => meta.required_links.get_mut("rename").unwrap().revision = 1,
            "optional variant" => plan.cases[0].variants[0].required = false,
            "optional check" => plan.cases[0].steps[0].checks[0].required = false,
            "removed check" => meta
                .required_links
                .get_mut("rename")
                .unwrap()
                .check_ids
                .push("saved".into()),
            "cleanup" => plan.cases[0].steps[0].cleanup = true,
            _ => {
                meta.plan_gaps
                    .insert("rename".into(), "Scope needs a decision".into());
            }
        }
        let counts = coverage(&meta, &plan, &run).unwrap().counts;
        assert_eq!((counts.passed, counts.required_gaps), (1, 1), "{change}");
    }
}

#[test]
fn measurement_units_and_tolerance_belong_to_the_frozen_check() {
    let (meta, mut plan, mut run) = sample();
    let spec = &mut plan.cases[0].steps[0].checks[0];
    spec.observed = "Elapsed time".into();
    spec.unit = "ms".into();
    spec.tolerance = Some(5.0);
    let check = &mut run.results[0].attempts[0].checks[0];
    check.expected = Some(json!(30));
    check.actual = Some(json!(33));
    let output = render(&meta, &plan, &run, &layout()).unwrap();
    for doc in [&output.report_html, &output.report_md] {
        for field in ["Elapsed time", "equals 30 ± 5 ms", "33 ms"] {
            assert!(doc.contains(field));
        }
    }
}

#[test]
fn a_journey_pass_does_not_verify_the_source_case() {
    let (mut meta, mut plan, mut run) = sample();
    let mut journey = plan.cases[0].clone();
    journey.id = "share-and-rename".into();
    journey.obligation_ids.clear();
    plan.selected[0].case_id.clone_from(&journey.id);
    plan.bindings[0].case_id.clone_from(&journey.id);
    run.results[0].case_id.clone_from(&journey.id);
    meta.journey_sources
        .insert(journey.id.clone(), "collaboration".into());
    plan.cases.push(journey);
    let output = render(&meta, &plan, &run, &layout()).unwrap();
    assert_eq!(output.counts.cases, 1);
    assert_eq!(output.counts.passed, 1);
    assert_eq!(output.counts.required_gaps, 1);
    assert!(
        output
            .summary_md
            .contains("Journey IDs in the case count · 1")
    );
    assert!(
        output
            .report_html
            .contains("Source procedure · collaboration")
    );
    assert!(output.report_html.contains("refusal / viewer was omitted"));
}

#[test]
fn distinguish_all_six_outcomes_and_an_unverified_native_pass() {
    use Outcome::*;
    let (meta, mut plan, mut run) = sample();
    for outcome in [Failed, Blocked, Skipped, Incomplete, Unverified] {
        let mut row = run.results[0].clone();
        row.target = format!("{outcome:?}").to_lowercase();
        row.outcome = outcome;
        let mut target = plan.targets[0].clone();
        target.id.clone_from(&row.target);
        plan.targets.push(target);
        if matches!(outcome, Blocked | Skipped) {
            row.attempts.clear();
        } else {
            let attempt = &mut row.attempts[0];
            attempt.outcome = outcome;
            attempt.native_outcome = Some(if outcome == Unverified {
                Passed
            } else {
                outcome
            });
            let check = &mut attempt.checks[0];
            check.outcome = outcome;
            check.actual = (outcome == Failed).then(|| json!(204));
        }
        run.results.push(row);
    }
    let output = render(&meta, &plan, &run, &layout()).unwrap();
    let c = output.counts;
    assert_eq!(
        (c.selected, c.started, c.checked, c.completed),
        (6, 4, 2, 2)
    );
    assert_eq!(
        (
            c.passed,
            c.failed,
            c.blocked,
            c.skipped,
            c.incomplete,
            c.unverified
        ),
        (1, 1, 1, 1, 1, 1)
    );
    assert_eq!(c.required_gaps, 1);
    for label in [
        "✓ Passed",
        "✕ Failed",
        "⊘ Blocked",
        "− Skipped",
        "◐ Incomplete",
        "? Unverified",
    ] {
        assert!(output.report_md.contains(label), "missing {label}");
    }
    assert!(output.report_md.contains("✓ Passed | ? Unverified"));
    assert!(
        output
            .report_md
            .contains("equals 403 | Not recorded | ? Unverified")
    );
}
