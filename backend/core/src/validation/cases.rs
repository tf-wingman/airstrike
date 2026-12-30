use std::collections::BTreeMap;

use airstrike_model::{Action, Behavior, Task, TestCase};

use crate::planner::{MAX_TRIALS_PER_ASSIGNMENT, step_inputs};

use super::{limits, references, step_output_allowed, valid_key};

pub(super) fn check(
    case: &TestCase,
    actions: &BTreeMap<&str, &Action>,
    behaviors: &BTreeMap<&str, &Behavior>,
) -> Result<(), String> {
    if !case.disabled && case.steps.is_empty() {
        return Err("At least one step is required".into());
    }
    if case.steps.len() > limits::STEPS {
        return Err(format!("At most {} steps are supported", limits::STEPS));
    }
    // Zero selects the default of one trial and a threshold of all trials.
    if case.trials as usize > MAX_TRIALS_PER_ASSIGNMENT || case.min_pass > case.trials.max(1) {
        return Err(format!(
            "Invalid pass threshold or more than {MAX_TRIALS_PER_ASSIGNMENT} trials"
        ));
    }
    for (role, key) in [("build", &case.build), ("fixture", &case.fixture)] {
        if !key.is_empty() && !valid_key(key) {
            return Err(format!("Invalid {role} command key"));
        }
    }
    let mut prior: BTreeMap<&str, &Task> = BTreeMap::new();
    for (i, step) in case.steps.iter().enumerate() {
        if !valid_key(&step.key) {
            return Err(format!("Invalid step key at position {}", i + 1));
        }
        if !actions.contains_key(step.action.as_str()) {
            return Err(format!("Unknown operation for step '{}'", step.key));
        }
        if step.timeout_ms > 86_400_000 {
            return Err(format!("Timeout exceeds 24 hours for step '{}'", step.key));
        }
        // Step order is executable. Every dependency must already be reachable.
        let inputs = references("earlier step", &step.requires, &prior)
            .and_then(|_| references("expected behavior", &step.behaviors, behaviors))
            .and_then(|_| step_inputs(step))
            .map_err(|e| format!("{e} at step '{}'", step.key))?;
        for input in inputs {
            if !prior
                .get(input.as_str())
                .is_some_and(|task| step_output_allowed(task))
            {
                return Err(format!(
                    "Step '{}' needs an earlier Agent or HTTP task for output '{input}'",
                    step.key
                ));
            }
        }
        for key in &step.behaviors {
            if behaviors[key.as_str()].action != step.action {
                return Err(format!(
                    "Expected behavior '{key}' belongs to a different operation than step '{}'",
                    step.key
                ));
            }
        }
        if prior.insert(step.key.as_str(), &step.task).is_some() {
            return Err(format!("Duplicate step key '{}'", step.key));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_model::Step;

    fn validate_case(case: &TestCase) -> Result<(), String> {
        let action = Action::default();
        let behavior = Behavior {
            action: "save".into(),
            ..Default::default()
        };
        check(
            case,
            &BTreeMap::from([("save", &action), ("read", &action)]),
            &BTreeMap::from([("saved", &behavior)]),
        )
    }

    fn example() -> TestCase {
        TestCase {
            steps: vec![
                Step {
                    key: "a".into(),
                    action: "save".into(),
                    behaviors: vec!["saved".into()],
                    ..Default::default()
                },
                Step {
                    key: "b".into(),
                    action: "read".into(),
                    requires: vec!["a".into()],
                    ..Default::default()
                },
            ],
            ..Default::default()
        }
    }

    #[test]
    fn require_earlier_steps_and_matching_action_bindings() {
        let mut case = example();
        validate_case(&case).unwrap();
        case.steps.reverse();
        assert!(validate_case(&case).unwrap_err().contains("earlier step"));
        case.steps.reverse();
        case.steps[1].behaviors.push("saved".into());
        assert!(
            validate_case(&case)
                .unwrap_err()
                .contains("different operation")
        );
        case.steps[1].behaviors.clear();
        case.steps[0].key = "_build".into();
        assert!(validate_case(&case).unwrap_err().contains("Invalid step"));
    }

    #[test]
    fn adaptive_input_requires_an_explicit_eligible_source_in_this_case() {
        let mut case = example();
        case.steps[0].task = Task::Http {
            url: "https://example.org/reply".into(),
            method: String::new(),
            body: String::new(),
        };
        let driver = |goal: &str| Task::Agent {
            agent: "driver".into(),
            goal: goal.into(),
            rationale: "Adapt a follow-up to the actual response".into(),
        };
        case.steps[1].task = driver("Follow up on {{step:a.stdout}}");
        validate_case(&case).unwrap();
        case.steps[0].task = driver("Propose a topic");
        validate_case(&case).unwrap();
        case.steps[0].task = Task::Command {
            command: "fixture".into(),
        };
        assert!(validate_case(&case).unwrap_err().contains("Agent or HTTP"));
        case.steps[0].task = driver("Propose a topic");
        case.steps[1].requires.clear();
        assert!(validate_case(&case).is_err());
        case.steps[1].requires.push("a".into());
        for invalid in [
            "{{step:b.stdout}}",
            "{{step:c.stdout}}",
            "{{step:a.stderr}}",
            "{{step:a",
        ] {
            case.steps[1].task = driver(invalid);
            assert!(validate_case(&case).is_err(), "{invalid}");
        }
    }

    #[test]
    fn enforce_finite_trial_thresholds_and_fixed_setup_commands() {
        let mut case = example();
        case.min_pass = 2;
        assert!(validate_case(&case).is_err());
        case.trials = 3;
        validate_case(&case).unwrap();
        case.trials = u32::MAX;
        assert!(validate_case(&case).is_err());
        case.trials = 2;
        case.fixture = "seed --reset".into();
        assert!(validate_case(&case).unwrap_err().contains("fixture"));
    }
}
