//! Evaluate recorded observations against the accepted checks.

mod compare;
mod grade;

use airstrike_model::*;

/// Whether this observation can supply a required output. A verified
/// refusal satisfies its check but does not create the requested state.
pub fn step_passed(plan: &Plan, assignment: &Assignment, step: &Step, obs: &Observation) -> bool {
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
                if b.expectation != Expectation::Allow {
                    return false;
                }
                if b.check.field == Field::Grade {
                    return grade::recorded(&plan.definition, b, obs)
                        .is_ok_and(|grade| grade.verdict == Verdict::Pass);
                }
                compare::resolve(&b.check, &assignment.config)
                    .and_then(|matcher| compare::matches(&matcher, obs))
                    .is_ok_and(|(passed, _)| passed)
            })
    })
}

#[cfg(test)]
mod prerequisites {
    use super::*;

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
            compare::matches(&plan.definition.behaviors[0].check, &obs)
                .unwrap()
                .0
        );
        assert!(!step_passed(&plan, &assignment, &Step::default(), &obs));
    }
}
