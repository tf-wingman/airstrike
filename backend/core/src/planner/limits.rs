use airstrike_model::Plan;
use std::collections::BTreeMap;
use std::io;

// Bound products of otherwise valid collections before allocating jobs,
// trial histories or comparison results. Large suites can launch in slices.
pub const MAX_ASSIGNMENTS: usize = 2048;
pub const MAX_TRIALS: usize = 4096;
pub const MAX_TRIALS_PER_ASSIGNMENT: usize = 1024;
pub const MAX_TRIAL_CHECKS: usize = 8192;
pub const MAX_OBLIGATIONS: usize = 16_384;
const MAX_TRIAL_STEPS: usize = 8192;
const MAX_PLAN_BYTES: usize = 10 * 1024 * 1024;

// Reserve room in the client response for observations and the assessment.
// Count serialized bytes without allocating another copy of the plan.
pub(super) struct Budget(usize);

impl Budget {
    pub(super) fn new() -> Self {
        Self(MAX_PLAN_BYTES)
    }

    pub(super) fn account(&mut self, value: &impl serde::Serialize) -> Result<(), String> {
        serde_json::to_writer(self, value)
            .map_err(|_| "The launch exceeds 10 MiB. Narrow the selected scope".into())
    }
}

impl io::Write for Budget {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0 = self
            .0
            .checked_sub(bytes.len())
            .ok_or_else(|| io::Error::other("Plan size limit exceeded"))?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Verify the total planned work before creating execution records.
pub fn check_limits(plan: &Plan) -> Result<(), String> {
    if plan.obligations.len() > MAX_OBLIGATIONS {
        return Err(format!(
            "At most {MAX_OBLIGATIONS} obligations fit in a launch"
        ));
    }
    if plan.assignments.len() > MAX_ASSIGNMENTS {
        return Err(format!(
            "At most {MAX_ASSIGNMENTS} assignments fit in a launch"
        ));
    }
    let cases: BTreeMap<_, _> = plan
        .definition
        .cases
        .iter()
        .map(|test| (test.key.as_str(), test))
        .collect();
    let mut trials = 0usize;
    let mut operations = 0usize;
    let mut checks = 0usize;
    for assignment in &plan.assignments {
        let count = assignment.trials as usize;
        if !(1..=MAX_TRIALS_PER_ASSIGNMENT).contains(&count) {
            return Err(format!(
                "Expected 1–{MAX_TRIALS_PER_ASSIGNMENT} trials per assignment"
            ));
        }
        let case = cases
            .get(assignment.case.as_str())
            .ok_or("Unknown case in launch")?;
        let step_count = super::active_steps(assignment, case).len();
        trials += count;
        operations = operations.saturating_add(step_count.saturating_mul(count));
        checks = checks.saturating_add(assignment.checks.len().saturating_mul(count));
        if trials > MAX_TRIALS || operations > MAX_TRIAL_STEPS || checks > MAX_TRIAL_CHECKS {
            return Err(format!(
                "Narrow the launch to {MAX_TRIALS} trials, {MAX_TRIAL_STEPS} steps and {MAX_TRIAL_CHECKS} assertions across trials"
            ));
        }
    }
    Budget::new().account(plan)
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_model::{Assignment, PlannedCheck, Step, TestCase};

    #[test]
    fn bound_work_across_all_assignments_and_repetitions() {
        let mut plan = Plan::default();
        plan.definition.cases.push(TestCase {
            steps: vec![Step::default(); 2],
            ..TestCase::default()
        });
        plan.assignments = vec![
            Assignment {
                trials: 1024,
                checks: vec![PlannedCheck::default(); 2],
                ..Assignment::default()
            };
            4
        ];
        assert!(check_limits(&plan).is_ok());
        plan.assignments[0].checks.push(PlannedCheck::default());
        assert!(check_limits(&plan).is_err());
        plan.assignments[0].checks.clear();
        plan.definition.cases[0].steps.push(Step::default());
        assert!(check_limits(&plan).is_err());
        plan.definition.cases[0].steps.pop();
        plan.assignments.push(Assignment {
            trials: 1,
            ..Assignment::default()
        });
        assert!(check_limits(&plan).is_err());
    }

    #[test]
    fn size_guard_counts_escaped_utf8_bytes_including_delimiters() {
        let mut budget = Budget(9);
        assert!(budget.account(&"é\n").is_ok()); // 6 bytes
        assert!(budget.account(&"a").is_ok());
        assert!(budget.account(&0).is_err());
    }
}
