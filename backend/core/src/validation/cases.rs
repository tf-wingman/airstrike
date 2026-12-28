use std::collections::BTreeMap;

use airstrike_model::{Action, Behavior, TestCase};

use crate::planner::MAX_TRIALS_PER_ASSIGNMENT;

use super::{limits, references, valid_key};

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
    let mut prior = BTreeMap::new();
    for (i, step) in case.steps.iter().enumerate() {
        if !valid_key(&step.key) {
            return Err(format!("Invalid step key at position {}", i + 1));
        }
        if !actions.contains_key(step.action.as_str()) {
            return Err(format!("Unknown action for step '{}'", step.key));
        }
        if step.timeout_ms > 86_400_000 {
            return Err(format!("Timeout exceeds 24 hours for step '{}'", step.key));
        }
        // Step order is executable. Every dependency must already be reachable.
        references("earlier step", &step.requires, &prior)
            .and_then(|_| references("behavior", &step.behaviors, behaviors))
            .map_err(|e| format!("{e} at step '{}'", step.key))?;
        for key in &step.behaviors {
            if behaviors[key.as_str()].action != step.action {
                return Err(format!(
                    "Behavior '{key}' belongs to a different action than step '{}'",
                    step.key
                ));
            }
        }
        if prior.insert(step.key.as_str(), ()).is_some() {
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
                .contains("different action")
        );
        case.steps[1].behaviors.clear();
        case.steps[0].key = "_build".into();
        assert!(validate_case(&case).unwrap_err().contains("Invalid step"));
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
