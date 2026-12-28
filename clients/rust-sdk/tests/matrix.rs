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
