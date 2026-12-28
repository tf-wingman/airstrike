use airstrike_model::{Assignment, Step, Task, TestCase};
use std::collections::BTreeSet;

/// Ordered step indices in a frozen assignment. Retain procedural setup and
/// cleanup, selected comparisons and every declared prerequisite. An Agent
/// action must support a selected check or be an explicit prerequisite.
/// A case selected solely as a prerequisite may have no checks at all.
pub fn active_steps(assignment: &Assignment, case: &TestCase) -> Vec<usize> {
    if assignment.checks.is_empty() {
        return (0..case.steps.len()).collect();
    }
    let observed: BTreeSet<_> = assignment
        .checks
        .iter()
        .map(|check| check.step.as_str())
        .collect();
    closure(case, |step| observed.contains(step.key.as_str())).0
}

/// Compute both the runnable sequence and the steps whose outputs are
/// required. The latter retain their validation checks under narrow scopes.
pub(super) fn closure(
    case: &TestCase,
    observed: impl Fn(&Step) -> bool,
) -> (Vec<usize>, BTreeSet<&str>) {
    let mut needed = BTreeSet::new();
    let mut selected = Vec::new();
    // Validation requires every edge to refer to an earlier step.
    for (index, step) in case.steps.iter().enumerate().rev() {
        let procedure = step.behaviors.is_empty() && !matches!(step.task, Task::Agent { .. });
        if procedure || observed(step) || needed.contains(step.key.as_str()) {
            needed.extend(step.requires.iter().map(String::as_str));
            selected.push(index);
        }
    }
    selected.reverse();
    (selected, needed)
}

pub(super) fn note_omissions(assignment: &mut Assignment, case: &TestCase) {
    let active = active_steps(assignment, case);
    if active.len() == case.steps.len() {
        return;
    }
    let skipped: Vec<_> = case
        .steps
        .iter()
        .enumerate()
        .filter(|(i, _)| active.binary_search(i).is_err())
        .map(|(_, step)| step.key.as_str())
        .collect();
    assignment.reasons.push(format!(
        "No selected check needs these steps — {}",
        skipped.join(", ")
    ));
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_model::{PlannedCheck, Step};

    #[test]
    fn preserve_procedures_and_required_drivers_without_unrelated_agent_turns() {
        let driver = Task::Agent {
            agent: "driver".into(),
            goal: "prompt".into(),
            rationale: "adaptive".into(),
        };
        let case = TestCase {
            steps: vec![
                Step {
                    key: "prepare".into(),
                    ..Default::default()
                },
                Step {
                    key: "unused".into(),
                    task: driver.clone(),
                    ..Default::default()
                },
                Step {
                    key: "prompt".into(),
                    task: driver,
                    ..Default::default()
                },
                Step {
                    key: "review".into(),
                    requires: vec!["prompt".into()],
                    behaviors: vec!["answer".into()],
                    ..Default::default()
                },
                Step {
                    key: "publish".into(),
                    behaviors: vec!["visible".into()],
                    ..Default::default()
                },
                Step {
                    key: "cleanup".into(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let mut assignment = Assignment {
            checks: vec![PlannedCheck {
                step: "review".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        assert_eq!(active_steps(&assignment, &case), [0, 2, 3, 5]);
        note_omissions(&mut assignment, &case);
        assert!(assignment.reasons[0].contains("unused, publish"));
    }
}
