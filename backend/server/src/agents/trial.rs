//! Isolated driver and grader invocations for selected checks.

use airstrike_core::{execution::Work, planner};
use airstrike_model::{Assignment, Plan, Step};
#[cfg(test)]
use uuid::Uuid;

mod deadline;
mod driver;
mod grading;
#[cfg(all(test, unix))]
mod integration;
mod judge;

fn frozen<'a>(plan: &'a Plan, assignment: &Assignment, step: &Step) -> Option<&'a Step> {
    plan.definition
        .cases
        .iter()
        .find(|case| case.key == assignment.case && !case.disabled)?
        .steps
        .iter()
        .find(|item| item.key == step.key)
}

/// Bind the original work and its expanded request to the accepted case.
fn permitted(plan: &Plan, assignment: &Assignment, step: &Step, work: &Work) -> bool {
    if work.attempt_id.is_nil()
        || plan.target_id.is_nil()
        || plan.truncated
        || !assignment.blocked.is_empty()
        || !plan.assignments.contains(assignment)
        || work.assignment_key != assignment.key
        || frozen(plan, assignment, step) != Some(&work.step)
    {
        return false;
    }
    let Ok(task) = planner::expand(&work.step.task, &assignment.config) else {
        return false;
    };
    let mut expected = work.step.clone();
    expected.task = task;
    &expected == step
}

#[cfg(test)]
fn fixture(plan: &Plan, assignment: &Assignment, step: &Step, attempt_id: Uuid) -> Work {
    Work {
        run_id: Uuid::now_v7(),
        job_id: Uuid::now_v7(),
        trial_id: Uuid::now_v7(),
        attempt_id,
        assignment_key: assignment.key.clone(),
        host: "fixture".into(),
        binding: "local".into(),
        step: frozen(plan, assignment, step).unwrap_or(step).clone(),
        outputs: Default::default(),
    }
}
