//! A request to run tests can fill gaps in an inferred specification. It
//! must never turn a failed assertion into a pass by moving its goal.

use std::collections::BTreeMap;

use airstrike_model::{Definition, Expectation};

mod cases;

pub(super) fn preserve_checks(current: &Definition, changes: &Definition) -> Result<(), String> {
    let previous: BTreeMap<_, _> = current.behaviors.iter().map(|b| (&b.key, b)).collect();
    for next in &changes.behaviors {
        let Some(old) = previous.get(&next.key) else {
            continue;
        };
        let fills_gap = old.expectation == Expectation::Unspecified
            && matches!(next.expectation, Expectation::Allow | Expectation::Refuse);
        if next.action != old.action
            || next.when != old.when
            || (old.critical && !next.critical)
            || (!fills_gap && (next.expectation != old.expectation || next.check != old.check))
        {
            return Err(format!(
                "Run requests preserve the assertion and coverage for '{}'. Use /edit to correct an inferred expected behavior.",
                old.key
            ));
        }
    }
    cases::preserve(&current.cases, &changes.cases)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::{Mode, author::parse};
    use airstrike_model::{AgentRole, Behavior, Field, Origin};

    #[test]
    fn a_run_can_complete_missing_expectations_and_refine_descriptions() {
        let mut current = Definition::default();
        current.behaviors.push(Behavior {
            key: "greeted".into(),
            action: "greet".into(),
            origin: Origin::Inferred,
            expectation: Expectation::Unspecified,
            critical: true,
            ..Default::default()
        });
        let mut next = current.behaviors[0].clone();
        next.expectation = Expectation::Allow;
        next.check.field = Field::HttpStatus;
        next.check.value = "200".into();
        next.source = "Product brief".into();
        let propose = |mode, next: &Behavior, current: &Definition| {
            let reply = serde_json::json!({
                "answer":"Refine the greeting assertion.",
                "changes":{"behaviors":[next]}
            });
            parse(AgentRole::Coordinator, mode, &reply.to_string(), current)
        };
        current = propose(Mode::Run, &next, &current)
            .unwrap()
            .changes
            .unwrap();
        next.description = "The service accepts a greeting.".into();
        assert!(propose(Mode::Run, &next, &current).is_ok());
        for edit in [
            |b: &mut Behavior| b.check.value = "500".into(),
            |b: &mut Behavior| b.check.field = Field::Grade,
            |b: &mut Behavior| b.critical = false,
            |b: &mut Behavior| b.action = "other".into(),
            |b: &mut Behavior| b.expectation = Expectation::NotApplicable,
            |b: &mut Behavior| b.when = BTreeMap::from([("lang".into(), vec!["en".into()])]),
        ] {
            let mut changed = next.clone();
            edit(&mut changed);
            assert!(propose(Mode::Run, &changed, &current).is_err_and(|error| {
                error.contains("assertion") && error.contains("expected behavior")
            }));
            assert!(propose(Mode::Edit, &changed, &current).is_ok());
        }
    }
}
