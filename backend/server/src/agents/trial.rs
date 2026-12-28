//! Isolated driver and grader invocations for selected checks.

use airstrike_core::planner;
use airstrike_model::{Assignment, Plan, Step};
use uuid::Uuid;

mod deadline;
mod driver;
mod grading;
#[cfg(all(test, unix))]
mod integration;
mod judge;

/// Bind a request to the accepted case. The only transformation allowed
/// between planning and dispatch is the planner's parameter expansion.
fn permitted(plan: &Plan, assignment: &Assignment, step: &Step, attempt_id: Uuid) -> bool {
    if attempt_id.is_nil()
        || plan.target_id.is_nil()
        || plan.truncated
        || !assignment.blocked.is_empty()
        || !plan.assignments.contains(assignment)
    {
        return false;
    }
    let Some(original) = plan
        .definition
        .cases
        .iter()
        .find(|case| case.key == assignment.case && !case.disabled)
        .and_then(|case| case.steps.iter().find(|item| item.key == step.key))
    else {
        return false;
    };
    let Ok(task) = planner::expand(&original.task, &assignment.config) else {
        return false;
    };
    let mut expected = original.clone();
    expected.task = task;
    &expected == step
}
