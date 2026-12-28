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
    assert_eq!(preview_cells(&plan)[1].status_label(), "Missing case");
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
