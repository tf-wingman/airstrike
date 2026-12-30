use airstrike_sdk::{Light, matrix_cells, model::*, preview_cells};
use uuid::Uuid;

fn obligation(key: &str) -> Obligation {
    Obligation {
        key: key.into(),
        action: "open".into(),
        behavior: key.into(),
        config: Labels::from([("os".into(), "linux".into())]),
        ..Default::default()
    }
}

#[test]
fn previews_distinguish_mapping_gaps_and_exclusions() {
    let mapped = obligation("opens");
    let missing = Obligation {
        disposition: Disposition::Missing,
        ..obligation("refuses")
    };
    let excluded = Obligation {
        disposition: Disposition::Excluded,
        config: Labels::new(),
        ..obligation("closes")
    };
    let mut plan = Plan {
        obligations: vec![mapped, excluded],
        ..Default::default()
    };
    let cells = preview_cells(&plan);
    assert_eq!(cells[0].row_label(), "Default");
    assert_eq!(cells[0].status_label(), "Excluded");
    assert_eq!(cells[1].row_label(), "os=linux");
    assert_eq!(cells[1].status_label(), "Mapped");
    assert!(cells.iter().all(|cell| cell.light == Light::Dash));
    plan.obligations.push(missing);
    assert_eq!(preview_cells(&plan)[1].status_label(), "Missing test case");
}

#[test]
fn grouped_results_count_each_obligation_once_and_link_jobs_by_assignment() {
    let job = Uuid::new_v4();
    let mut run = Run::default();
    run.plan.obligations = vec![
        obligation("opens"),
        obligation("reads"),
        Obligation {
            disposition: Disposition::Unselected,
            ..obligation("writes")
        },
    ];
    run.plan.assignments.push(Assignment {
        key: "a".into(),
        case: "lifecycle".into(),
        trials: 12,
        checks: ["opens", "opens", "reads"]
            .map(|key| PlannedCheck {
                obligation: key.into(),
                ..Default::default()
            })
            .into(),
        ..Default::default()
    });
    run.jobs.push(Job {
        id: job,
        assignment_key: "a".into(),
        ..Default::default()
    });
    run.assessment.cells = vec![
        Cell {
            obligation: "opens".into(),
            verdict: Verdict::Fail,
            reason: "refused".into(),
            ..Default::default()
        },
        Cell {
            obligation: "reads".into(),
            verdict: Verdict::Running,
            ..Default::default()
        },
        Cell {
            obligation: "writes".into(),
            verdict: Verdict::Error,
            ..Default::default()
        },
    ];
    let cell = matrix_cells(&run).pop().unwrap();
    assert_eq!(cell.cases, ["lifecycle"]);
    assert_eq!(cell.jobs, [job]);
    assert_eq!(cell.behaviors, ["opens", "reads", "writes"]);
    assert_eq!(
        cell.counts,
        Counts {
            fail: 1,
            running: 1,
            ..Default::default()
        }
    );
    assert_eq!(cell.light, Light::Red);
    assert!(cell.active);
    assert_eq!(cell.reasons, ["opens · refused"]);
    run.assessment.cells.truncate(1);
    run.assessment.cells[0].verdict = Verdict::Pass;
    let cell = matrix_cells(&run).pop().unwrap();
    assert_eq!(cell.light, Light::Yellow);
    assert_eq!(cell.status_label(), "Partial");
    assert_eq!(cell.missing_results, 1);
}

#[test]
fn only_passing_selected_refusals_receive_a_verified_refusal_label() {
    let mut run = Run::default();
    run.plan.definition.behaviors.push(Behavior {
        key: "denied".into(),
        expectation: Expectation::Refuse,
        ..Default::default()
    });
    run.plan.obligations.push(obligation("denied"));
    run.assessment.cells.push(Cell {
        obligation: "denied".into(),
        verdict: Verdict::Pass,
        ..Default::default()
    });
    assert_eq!(preview_cells(&run.plan)[0].verified_refusals, 0);
    assert_eq!(
        matrix_cells(&run)[0].status_label(),
        "Pass · Verified refusal"
    );
    run.assessment.cells[0].verdict = Verdict::Fail;
    assert_eq!(matrix_cells(&run)[0].verified_refusals, 0);
    run.assessment.cells[0].verdict = Verdict::Pass;
    run.plan.obligations[0].disposition = Disposition::Unselected;
    assert_eq!(matrix_cells(&run)[0].verified_refusals, 0);
}

#[test]
fn an_action_without_behaviors_has_a_visible_gap_and_no_phantom_links() {
    let plan = Plan {
        obligations: vec![Obligation {
            key: "open-gap".into(),
            action: "open".into(),
            disposition: Disposition::Unspecified,
            reason: "No behavior specified".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    let gap = preview_cells(&plan).pop().unwrap();
    assert!(gap.behaviors.is_empty());
    assert_eq!(gap.action, "open");
    assert_eq!(gap.status_label(), "Unspecified");
    assert_eq!(gap.reasons, ["open · No behavior specified"]);
}

#[test]
fn matrix_summaries_use_testing_terms_without_changing_the_frozen_evidence() {
    let mut run = Run::default();
    run.plan.obligations = vec![
        Obligation {
            disposition: Disposition::Unspecified,
            reason: "No behavior declared for this action".into(),
            behavior: String::new(),
            ..obligation("missing")
        },
        obligation("contents"),
    ];
    run.assessment.cells.push(Cell {
        obligation: "contents".into(),
        reason: "Missing or conflicting planned checks".into(),
        verdict: Verdict::Error,
        ..Default::default()
    });
    let frozen = serde_json::to_value(&run).unwrap();
    let summary = matrix_cells(&run).pop().unwrap();
    assert_eq!(
        summary.reasons,
        [
            "contents · Missing or conflicting planned assertions",
            "open · No expected behavior declared for this operation"
        ]
    );
    assert_eq!(serde_json::to_value(&run).unwrap(), frozen);
}

#[test]
fn provisional_grades_only_mark_their_assessed_action_and_configuration() {
    let mut run = Run::default();
    for (key, os) in [("a", "linux"), ("b", "macos")] {
        run.plan.obligations.push(Obligation {
            key: key.into(),
            config: Labels::from([("os".into(), os.into())]),
            ..obligation("opens")
        });
        run.plan.assignments.push(Assignment {
            key: key.into(),
            checks: vec![PlannedCheck {
                key: format!("check-{key}"),
                obligation: key.into(),
                ..Default::default()
            }],
            ..Default::default()
        });
        run.assessment.cells.push(Cell {
            obligation: key.into(),
            verdict: Verdict::Pass,
            ..Default::default()
        });
    }
    run.assessment.checks.push(CheckResult {
        key: "check-a".into(),
        assignment_key: "a".into(),
        provisional: true,
        ..Default::default()
    });
    assert!(
        preview_cells(&run.plan)
            .iter()
            .all(|cell| !cell.provisional)
    );
    let cells = matrix_cells(&run);
    assert!(cells[0].provisional);
    assert!(!cells[1].provisional);
    assert!(cells.iter().all(|cell| cell.light == Light::Green));
    run.assessment.checks[0].assignment_key = "b".into();
    assert!(matrix_cells(&run).iter().all(|cell| !cell.provisional));
}

#[test]
fn named_rows_and_columns_select_exact_frozen_behavior_evidence() {
    use airstrike_sdk::{SpecGrid, column_label, intent_label, intent_symbol};
    let mut run: Run = serde_json::from_value(serde_json::json!({
        "plan": {
            "definition": {
                "actions":[{"key":"open","name":"Open"}],
                "behaviors":[{"key":"opens","action":"open","name":"Unlocks"}],
                "matrices":[
                    {"key":"details","columns":["behavior:reads","behavior:opens","behavior:writes","behavior:closes","behavior:denies"],
                     "variants":[
                        {"config":{"os":"mac"},"cells":{"behavior:reads":"required"}},
                        {"config":{"os":"linux"},"cells":{"behavior:opens":"required","behavior:reads":"required","behavior:writes":"off","behavior:denies":"not_applicable"}}
                     ]},
                    {"key":"summary","columns":["action:open"],
                     "variants":[{"config":{"os":"linux"},"cells":{"action:open":"required"}}]}
                ]},
            "assignments":[{"key":"a","case":"open-vault","checks":[{"key":"witness","obligation":"opens"}]}]
        },
        "assessment":{"cells":[
            {"obligation":"reads","verdict":"fail"},
            {"obligation":"opens","verdict":"pass"},
            {"obligation":"writes","verdict":"running"}
        ]}
    })).unwrap();
    run.plan.obligations = ["opens", "reads", "writes", "closes", "denies"]
        .map(obligation)
        .into();
    run.plan.obligations[0].checks.push("witness".into());
    let job = Uuid::new_v4();
    run.jobs.push(Job {
        id: job,
        assignment_key: "a".into(),
        ..Default::default()
    });
    let preview = SpecGrid::preview(&run.plan, "details");
    assert_eq!(preview.get(1, 1).unwrap().status_label(), "Mapped");
    let grid = SpecGrid::execution(&run, "details");
    assert!(grid.get(0, 0).is_none());
    assert_eq!(grid.get(1, 0).unwrap().light, Light::Red);
    let cell = grid.get(1, 1).unwrap();
    assert_eq!(cell.light, Light::Green);
    assert_eq!(cell.jobs, [job]);
    assert_eq!(cell.obligations, ["opens"]);
    assert_eq!(cell.checks, ["witness"]);
    assert_eq!(cell.cases, ["open-vault"]);
    assert!((2..5).all(|col| grid.get(1, col).is_none()));
    let summary = SpecGrid::execution(&run, "summary");
    let aggregate = summary.get(0, 0).unwrap();
    assert_eq!(aggregate.light, Light::Red);
    assert!(aggregate.active);
    assert!(SpecGrid::execution(&run, "missing").get(0, 0).is_none());
    assert_eq!(column_label(&run.plan.definition, "action:open"), "Open");
    assert_eq!(
        column_label(&run.plan.definition, "behavior:opens"),
        "Unlocks"
    );
    assert_eq!(
        column_label(&run.plan.definition, "behavior:reads"),
        "reads"
    );
    assert_eq!(intent_symbol(Some(CellIntent::Off)), "☐");
    assert_eq!(intent_label(None), "Undecided");
}

#[test]
fn explicitly_requested_gaps_do_not_leak_into_overlapping_action_columns() {
    use airstrike_sdk::SpecGrid;
    let mut plan: Plan = serde_json::from_value(serde_json::json!({
        "definition":{
            "behaviors":[
                {"key":"opens","action":"open"},
                {"key":"apple","action":"open","when":{"os":["mac"]}},
                {"key":"unused","action":"open","expectation":"not_applicable"}
            ],
            "matrices":[
                {"key":"all","columns":["action:open"],"variants":[
                    {"config":{"os":"linux"},"cells":{"action:open":"required"}}
                ]},
                {"key":"explicit","columns":["behavior:apple","behavior:unused"],"variants":[
                    {"config":{"os":"linux"},"cells":{"behavior:apple":"required","behavior:unused":"required"}}
                ]}
            ]
        }
    })).unwrap();
    plan.obligations.push(obligation("opens"));
    for key in ["apple", "unused"] {
        plan.obligations.push(Obligation {
            disposition: Disposition::Unspecified,
            ..obligation(key)
        });
    }
    let grouped = SpecGrid::preview(&plan, "all");
    assert_eq!(grouped.get(0, 0).unwrap().obligations, ["opens"]);
    assert_eq!(grouped.get(0, 0).unwrap().status_label(), "Mapped");
    let explicit = SpecGrid::preview(&plan, "explicit");
    assert_eq!(explicit.get(0, 0).unwrap().status_label(), "Unspecified");
    assert_eq!(explicit.get(0, 1).unwrap().status_label(), "Unspecified");
}

#[test]
fn product_evidence_follows_exact_coordinates_and_local_expectations() {
    use airstrike_sdk::SpecGrid;
    let mut plan: Plan = serde_json::from_value(serde_json::json!({
        "definition":{
            "dimensions":[{"key":"os","values":["mac","linux","bsd","win"]}],
            "behaviors":[{"key":"opens","action":"open"},{"key":"denies","action":"open"}],
            "matrices":[{"key":"docs","dimensions":["os"],"columns":["action:open"],
                "product":{"default":"required","overrides":[
                    {"config":{"os":"mac"},"cells":{"action:open":{"intent":"off"}}},
                    {"config":{"os":"linux"},"cells":{"action:open":{"expected":{"behaviors":["denies"]}}}},
                    {"config":{"os":"bsd"},"cells":{"action:open":{"expected":{"text":"Ask for a password"}}}}
                ]}}]
        }
    })).unwrap();
    for os in ["mac", "linux", "bsd", "win"] {
        for key in ["opens", "denies"] {
            plan.obligations.push(Obligation {
                key: format!("{os}-{key}"),
                config: Labels::from([("os".into(), os.into())]),
                ..obligation(key)
            });
        }
    }
    plan.obligations.push(Obligation {
        config: Labels::from([("os".into(), "bsd".into())]),
        behavior: String::new(),
        disposition: Disposition::Unspecified,
        ..obligation("gap")
    });
    let grid = SpecGrid::preview(&plan, "docs");
    assert!(grid.get(0, 0).is_none());
    assert_eq!(grid.get(1, 0).unwrap().obligations, ["linux-denies"]);
    assert_eq!(grid.get(2, 0).unwrap().obligations, ["gap"]);
    assert_eq!(grid.get(3, 0).unwrap().obligations.len(), 2);
    plan.scope.matrix = Some("another".into());
    assert_eq!(SpecGrid::preview(&plan, "docs").iter().count(), 0);
}
