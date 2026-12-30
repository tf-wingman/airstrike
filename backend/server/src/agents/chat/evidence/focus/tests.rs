use super::*;
use crate::agents::chat::evidence::summarize;
use uuid::Uuid;

fn frozen() -> (Run, ChatView) {
    let target = Uuid::now_v7();
    let run_id = Uuid::now_v7();
    let run = serde_json::from_value(json!({
        "id":run_id,"target_id":target,
        "jobs":[{
            "id":Uuid::now_v7(),"assignment_key":"export-job","host":"lab","status":"finished",
            "trials":[{"attempts":[{"observations":[{"stdout":"sensitive log"}]}]}]
        }],
        "plan":{
            "target_id":target,
            "definition":{
                "cases":[{"key":"export"}],
                "matrices":[{
                    "key":"formats","dimensions":["format"],
                    "columns":["action:write","behavior:receipt"],
                    "variants":[{"config":{"format":"pdf"},"cells":{
                        "action:write":"required","behavior:receipt":"off"
                    }}]
                }],
                "behaviors":[
                    {"key":"saved","action":"write"},
                    {"key":"markup","action":"write","when":{"format":["html"]}}
                ]
            },
            "assignments":[{"key":"export-job","case":"export","checks":[{"key":"a"}],
                "config":{"format":"pdf","password_override":"sensitive config"}}],
            "obligations":[
                {"key":"save","action":"write","behavior":"saved","config":{"format":"pdf"},
                 "checks":["a"],"disposition":"selected"},
                {"key":"other","action":"write","behavior":"saved","config":{"format":"html"},
                 "checks":["b"]},
                {"key":"restricted","action":"write","behavior":"markup","config":{"format":"pdf"},
                 "checks":["c"]},
                {"key":"shared","behavior":"receipt","config":{"format":"pdf"},"checks":["d"]}
            ]
        },
        "assessment":{
            "cells":[{"obligation":"save","verdict":"pass"}],
            "checks":[
                {"key":"b","verdict":"fail","actual":"unrelated failure"},
                {"key":"c","verdict":"fail"},
                {"key":"d","verdict":"error"},
                {"key":"a","assignment_key":"export-job","verdict":"pass","actual":"Bearer do-not-display"}
            ]
        }
    })).unwrap();
    let view = ChatView {
        target_id: target,
        run_id: Some(run_id),
        kind: "cell".into(),
        key: "formats".into(),
        config: [("format".into(), "pdf".into())].into(),
        column: "action:write".into(),
        ..Default::default()
    };
    (run, view)
}

#[test]
fn frozen_rows_cells_and_results_use_their_own_checks_even_when_other_rows_failed() {
    let (run, mut view) = frozen();
    for kind in ["cell", "row", "result"] {
        view.kind = kind.into();
        if kind != "cell" {
            view.column.clear();
        }
        if kind == "result" {
            view.key = "save".into();
        }
        let data = summarize(&run, select(&run, &view).unwrap());
        assert_eq!(data["total_checks"], 4);
        assert_eq!(data["check_sample_scope"], "selection");
        assert_eq!(data["selection"]["check_counts"]["pass"], 1);
        assert_eq!(data["selection"]["obligation_sample"][0]["verdict"], "pass");
        if kind == "result" {
            assert_eq!(
                data["selection"]["variant"]["config_sample"]["format"],
                "pdf"
            );
        }
        assert_eq!(data["check_sample"].as_array().unwrap().len(), 1);
        assert_eq!(data["check_sample"][0]["key"], "a");
        assert!(!data.to_string().contains("do-not-display"));
        assert!(!data.to_string().contains("unrelated failure"));
        assert!(!data.to_string().contains("sensitive log"));
    }
}

#[test]
fn chat_translates_engine_reasons_but_preserves_observations_and_the_frozen_record() {
    use airstrike_model::{Disposition, Verdict};

    let (mut run, view) = frozen();
    let check = run.assessment.checks.last_mut().unwrap();
    check.verdict = Verdict::Error;
    check.reason = "Missing behavior in the plan".into();
    check.actual = "check the action".into();
    run.assessment.cells[0].reason = "Missing or conflicting planned checks".into();
    let data = summarize(&run, select(&run, &view).unwrap());
    let sample = &data["check_sample"][0];
    assert_eq!(sample["reason"], "Missing expected behavior in the plan");
    assert_eq!(sample["actual"], "check the action");
    assert_eq!(
        data["selection"]["obligation_sample"][0]["assessment"],
        "Missing or conflicting planned assertions"
    );
    let item = &mut run.plan.obligations[0];
    item.disposition = Disposition::Missing;
    item.checks.clear();
    item.reason = "No enabled case implements this behavior".into();
    let data = summarize(&run, select(&run, &view).unwrap());
    assert_eq!(
        data["selection"]["obligation_sample"][0]["reason"],
        "No enabled case implements this expected behavior"
    );
    assert_eq!(
        run.plan.obligations[0].reason,
        "No enabled case implements this behavior"
    );
}

#[test]
fn only_the_saved_intent_and_selected_matrix_can_supply_a_result() {
    let (mut run, mut view) = frozen();
    view.column = "behavior:receipt".into();
    view.from = Some(CellIntent::Required);
    let selected = select(&run, &view).unwrap().unwrap();
    assert_eq!(selected.summary["frozen_intent"], "off");
    assert!(selected.checks.is_empty());
    view.column = "action:write".into();
    run.plan.scope.matrix = Some("another".into());
    assert!(select(&run, &view).unwrap().unwrap().checks.is_empty());
}

#[test]
fn job_and_case_selections_require_the_exact_assignment() {
    let (run, mut view) = frozen();
    view.job_id = Some(run.jobs[0].id);
    for (kind, key) in [("job", ""), ("case", "export")] {
        view.kind = kind.into();
        view.key = key.into();
        let selected = select(&run, &view).unwrap().unwrap();
        assert_eq!(selected.summary["job"]["host"], "lab");
        let variant = &selected.summary["job"]["variant"];
        assert_eq!(variant["total_dimensions"], 2);
        assert_eq!(variant["config_sample"], json!({"format":"pdf"}));
        assert_eq!(selected.checks.len(), 1);
        assert_eq!(selected.checks[0].key, "a");
    }
    view.key = "other".into();
    assert!(matches!(select(&run, &view), Err(Error::NotFound)));
    view.job_id = Some(Uuid::now_v7());
    assert!(matches!(select(&run, &view), Err(Error::NotFound)));
}

#[test]
fn exact_references_never_expand_to_a_different_row_or_target() {
    let (run, mut view) = frozen();
    view.config.clear();
    assert!(matches!(select(&run, &view), Err(Error::NotFound)));
    view.target_id = Uuid::now_v7();
    assert!(matches!(select(&run, &view), Err(Error::Forbidden)));
    view.target_id = run.target_id;
    view.run_id = Some(Uuid::now_v7());
    assert!(select(&run, &view).unwrap().is_none());
}
