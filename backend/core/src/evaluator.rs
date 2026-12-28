//! Evaluate recorded observations against the accepted checks.

mod assessment;
mod calibration;
mod cells;
mod checks;
mod compare;
mod decision;
mod excerpts;
mod grade;
mod history;
mod outcome;
#[cfg(test)]
mod scenarios;

use airstrike_model::*;
pub use assessment::{VERSION, assess, replay};
pub use calibration::{calibration, validate_reference};
pub use cells::cells;
pub use checks::{can_evaluate, checks};
pub use decision::decide;

/// Can this job supply required state to a dependent case? A statistical
/// threshold can settle an obligation even if a particular output is absent.
/// A prerequisite needs a verified output from every requested trial.
pub fn job_passed(run: &Run, job: &Job) -> bool {
    if job.status != State::Finished || job.quarantined {
        return false;
    }
    let plan = &run.plan;
    let Some(assignment) = plan
        .assignments
        .iter()
        .find(|a| a.key == job.assignment_key)
    else {
        return false;
    };
    let Some(case) = plan
        .definition
        .cases
        .iter()
        .find(|c| c.key == assignment.case)
    else {
        return false;
    };
    let trials = history::trials(job, assignment.trials.max(1));
    let mut patterns = compare::Patterns::default();
    let active = crate::planner::active_steps(assignment, case);
    !active.is_empty()
        && (1..=assignment.trials.max(1)).all(|ordinal| {
            let Some(Ok(trial)) = trials.get(&ordinal) else {
                return false;
            };
            let Ok(Some(attempt)) = history::attempt(trial) else {
                return false;
            };
            if attempt.status != State::Finished {
                return false;
            }
            let receipts = history::receipts(attempt);
            active.iter().all(|&index| {
                let step = &case.steps[index];
                matches!(receipts.get(step.key.as_str()), Some(Ok(obs))
                    if ready(plan, assignment, step, obs, &mut patterns))
            })
        })
}

/// Whether this observation can supply a required output. A verified
/// refusal satisfies its check but does not create the requested state.
pub fn step_passed(plan: &Plan, assignment: &Assignment, step: &Step, obs: &Observation) -> bool {
    ready(
        plan,
        assignment,
        step,
        obs,
        &mut compare::Patterns::default(),
    )
}

fn ready(
    plan: &Plan,
    assignment: &Assignment,
    step: &Step,
    obs: &Observation,
    patterns: &mut compare::Patterns,
) -> bool {
    if obs.step != step.key || obs.state != ObservationState::Completed {
        return false;
    }
    let mut checks = assignment
        .checks
        .iter()
        .filter(|c| c.step == step.key)
        .peekable();
    if checks.peek().is_none() {
        return obs.exit_code.is_none_or(|code| code == 0)
            && obs
                .http_status
                .is_none_or(|code| (200..300).contains(&code))
            && (obs.exit_code.is_some() || obs.http_status.is_some());
    }
    checks.all(|check| {
        plan.definition
            .behaviors
            .iter()
            .find(|b| b.key == check.behavior)
            .is_some_and(|b| {
                b.expectation == Expectation::Allow
                    && outcome::observed(
                        &plan.definition,
                        &assignment.config,
                        step,
                        b,
                        obs,
                        patterns,
                    )
                    .verdict
                        == Verdict::Pass
            })
    })
}

#[cfg(test)]
mod prerequisites {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn an_unavailable_trial_output_blocks_a_dependent_job() {
        let mut run = Run::default();
        run.plan.assignments.push(Assignment {
            trials: 2,
            min_pass: 1,
            checks: vec![PlannedCheck::default()],
            ..Default::default()
        });
        run.plan.definition.behaviors.push(Behavior {
            check: Matcher {
                value: "0".into(),
                ..Default::default()
            },
            ..Default::default()
        });
        run.plan.definition.cases.push(TestCase {
            steps: vec![
                Step {
                    key: "skipped".into(),
                    behaviors: vec!["omitted".into()],
                    ..Default::default()
                },
                Step::default(),
            ],
            ..Default::default()
        });
        let mut job = Job {
            status: State::Finished,
            ..Default::default()
        };
        for ordinal in 1..=2 {
            let attempt = Attempt {
                id: Uuid::now_v7(),
                ordinal: 1,
                status: State::Finished,
                observations: vec![Observation {
                    exit_code: Some(0),
                    ..Default::default()
                }],
                ..Default::default()
            };
            job.trials.push(Trial {
                id: Uuid::now_v7(),
                ordinal,
                attempts: vec![attempt],
            });
        }
        assert!(job_passed(&run, &job));
        job.trials[0].attempts[0].observations.clear();
        assert!(!job_passed(&run, &job));
    }

    #[test]
    fn an_unchecked_step_needs_a_successful_completion_receipt() {
        let valid = |obs: &Observation| {
            step_passed(
                &Plan::default(),
                &Assignment::default(),
                &Step::default(),
                obs,
            )
        };
        let mut obs = Observation::default();
        assert!(!valid(&obs));
        obs.http_status = Some(204);
        assert!(valid(&obs));
        obs.http_status = Some(403);
        assert!(!valid(&obs));
        obs.http_status = None;
        obs.exit_code = Some(0);
        assert!(valid(&obs));
        obs.state = ObservationState::Aborted;
        assert!(!valid(&obs));
    }

    #[test]
    fn a_verified_refusal_does_not_produce_the_required_output() {
        let mut plan = Plan::default();
        plan.definition.behaviors.push(Behavior {
            check: Matcher {
                value: "1".into(),
                ..Default::default()
            },
            expectation: Expectation::Refuse,
            ..Default::default()
        });
        let mut assignment = Assignment::default();
        assignment.checks.push(PlannedCheck::default());
        let obs = Observation {
            exit_code: Some(1),
            ..Default::default()
        };
        assert!(
            compare::matches(
                &plan.definition.behaviors[0].check,
                &obs,
                &mut compare::Patterns::default()
            )
            .unwrap()
            .0
        );
        assert!(!step_passed(&plan, &assignment, &Step::default(), &obs));
    }
}
