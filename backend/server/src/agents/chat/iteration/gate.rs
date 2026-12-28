//! One opt-in follow-up may add checks to already exercised steps.

use std::collections::BTreeMap;

use airstrike_core::evaluator;
use airstrike_model::{ObservationState, Run, State};

/// A finished run can still contain an aborted job, skipped observations,
/// failed recovery attempts or a threshold masking an unresolved check.
pub(super) fn reviewable(run: &Run) -> bool {
    if run.status != State::Finished
        || run.parent_run_id.is_some()
        || run.started_at.is_none()
        || run.finished_at.is_none()
        || run.plan.truncated
        || run.jobs.is_empty()
        || run.jobs.len() != run.plan.assignments.len()
        || !run.assessment.verdict.evaluated()
        || run.assessment.checks.is_empty()
        || !run.assessment.checks.iter().all(|c| c.verdict.evaluated())
    {
        return false;
    }
    let mut roster: BTreeMap<_, _> = run
        .plan
        .assignments
        .iter()
        .map(|a| (&a.key, a.trials as usize))
        .collect();
    run.jobs.iter().all(|job| {
        job.status == State::Finished
            && !job.held
            && !job.cutoff
            && !job.quarantined
            && !job.trials.is_empty()
            && roster.remove(&job.assignment_key) == Some(job.trials.len())
            && job.trials.iter().all(|trial| {
                let [attempt] = trial.attempts.as_slice() else {
                    return false;
                };
                attempt.status == State::Finished
                    && attempt.ordinal == 1
                    && attempt.finished_at.is_some()
                    && !attempt.observations.is_empty()
                    && attempt.observations.iter().all(|o| {
                        o.state == ObservationState::Completed
                            && o.grades.iter().all(|g| g.verdict.evaluated())
                            && (o.exit_code.is_some()
                                || o.http_status.is_some()
                                || !o.stdout.is_empty()
                                || !o.stderr.is_empty()
                                || !o.data.is_null()
                                || !o.files.is_empty())
                    })
            })
    }) && evaluator::replay(run).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_core::{execution, planner};
    use airstrike_model::{Observation, TargetDetail};
    use serde_json::json;
    use uuid::Uuid;

    fn detail() -> TargetDetail {
        serde_json::from_value(json!({
            "target":{"id":Uuid::now_v7(),"revision":1},
            "definition":{
                "hosts":[{"key":"test","binding":"local","test":true}],
                "actions":[{"key":"open"}],
                "behaviors":[{"key":"accepted","action":"open",
                    "check":{"field":"http_status","value":"200"}}],
                "cases":[{"key":"home","origin":"inferred","steps":[{
                    "key":"read","action":"open","behaviors":["accepted"],
                    "task":{"kind":"http","url":"https://example.org"}
                }]}]
            }
        }))
        .unwrap()
    }

    fn prepare(detail: &TargetDetail) -> Run {
        let plan = planner::compile(detail, &Default::default()).unwrap();
        execution::create(plan, "Coordinator").unwrap()
    }

    fn finished(status: u16) -> Run {
        let mut run = prepare(&detail());
        let work = execution::admit(&mut run, &[]).unwrap().unwrap();
        let receipt = Observation {
            step: work.step.key.clone(),
            http_status: Some(status),
            stdout: "Welcome".into(),
            ..Default::default()
        };
        execution::record(&mut run, &work, receipt).unwrap();
        run
    }

    #[test]
    fn a_product_failure_is_reviewable_but_a_partial_or_recovered_run_is_not() {
        assert!(reviewable(&finished(200)));
        let run = finished(500);
        assert!(reviewable(&run));
        for edit in [
            |r: &mut Run| r.parent_run_id = Some(Uuid::now_v7()),
            |r: &mut Run| r.jobs[0].held = true,
            |r: &mut Run| r.jobs[0].quarantined = true,
            |r: &mut Run| r.jobs[0].cutoff = true,
            |r: &mut Run| r.jobs[0].status = State::Aborted,
            |r: &mut Run| r.jobs[0].trials[0].attempts[0].observations.clear(),
            |r: &mut Run| {
                r.jobs[0].trials[0].attempts[0].observations[0].state = ObservationState::Uncertain
            },
            |r: &mut Run| {
                r.jobs[0].trials[0].attempts[0].observations[0].state = ObservationState::Blocked
            },
            |r: &mut Run| r.jobs[0].trials[0].attempts.insert(0, Default::default()),
            |r: &mut Run| r.assessment.checks.clear(),
            |r: &mut Run| r.assessment.digest.clear(),
        ] {
            let mut invalid = run.clone();
            edit(&mut invalid);
            assert!(!reviewable(&invalid));
        }
    }
}
