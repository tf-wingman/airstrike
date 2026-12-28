use crate::programs;
use airstrike_model::{Attempt, ObservationState, Plan, State, Task, Trial};

/// A replacement attempt can be considered only before a product response.
/// This evidence test is shared with replay. It does not authorize dispatch.
pub(crate) fn before_response(attempt: &Attempt) -> bool {
    let [obs] = attempt.observations.as_slice() else {
        return false;
    };
    attempt.status == State::Error
        && obs.state == ObservationState::Error
        && obs.http_status.is_none()
        && obs.exit_code.is_none()
        && obs.stdout.is_empty()
        && obs.stderr.is_empty()
        && obs.files.is_empty()
        && obs.grades.is_empty()
        && (obs.data.is_null() || obs.data == serde_json::json!({"transport":"not_connected"}))
}

/// Check the plan's recovery rule against the supplied trial without scheduling
/// work. Only explicitly named cases can repeat. Earlier setup or a product
/// response would make the next invocation a different sample.
pub fn authorized(plan: &Plan, assignment_key: &str, trial: &Trial) -> bool {
    let Some(assignment) = plan.assignments.iter().find(|a| a.key == assignment_key) else {
        return false;
    };
    let limit = programs::retry_limit(&plan.definition, &assignment.case);
    if trial.attempts.is_empty() || trial.attempts.len() > limit as usize {
        return false;
    }
    let Some(case) = plan
        .definition
        .cases
        .iter()
        .find(|c| c.key == assignment.case)
    else {
        return false;
    };
    if !case.build.is_empty() || !case.fixture.is_empty() {
        return false;
    }
    let selected = crate::planner::active_steps(assignment, case);
    let Some(first) = selected.first().and_then(|index| case.steps.get(*index)) else {
        return false;
    };
    trial.attempts.iter().all(|attempt| {
        let [obs] = attempt.observations.as_slice() else {
            return false;
        };
        if !super::before_response(attempt) || obs.step != first.key {
            return false;
        }
        match &first.task {
            Task::Echo { .. } => obs.data.is_null(),
            Task::Http { method, body, .. } if body.is_empty() => {
                // Only the HTTP worker can attest to a pre-dispatch failure.
                // Never infer this from an error string, timeout or missing reply.
                matches!(
                    method.to_ascii_uppercase().as_str(),
                    "" | "GET" | "HEAD" | "OPTIONS"
                ) && obs.data == serde_json::json!({"transport":"not_connected"})
            }
            _ => false,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::execution::{admit, example, record, retry_permitted};
    use airstrike_model::{Observation, Program, ProgramKind, Run};

    fn retrieval(method: &str) -> Run {
        let mut run = example(&["read"], 1, 1);
        run.plan.definition.cases[0].steps[0].task = Task::Http {
            url: "https://example.com/post".into(),
            method: method.into(),
            body: String::new(),
        };
        run.plan.definition.programs.push(Program {
            key: "recovery".into(),
            kind: ProgramKind::Recovery,
            content: r#"{"cases":["example"],"max_retries":1}"#.into(),
            active: true,
            ..Default::default()
        });
        run
    }

    fn offline() -> Observation {
        Observation {
            step: "read".into(),
            state: ObservationState::Error,
            data: serde_json::json!({"transport":"not_connected"}),
            ..Default::default()
        }
    }

    #[test]
    fn exhausted_recovery_keeps_both_attempts_under_one_trial() {
        let mut run = retrieval("GET");
        let first = admit(&mut run, &[]).unwrap().unwrap();
        record(&mut run, &first, offline()).unwrap();
        assert!(retry_permitted(
            &run.plan,
            &first.assignment_key,
            &run.jobs[0].trials[0],
        ));
        let second = admit(&mut run, &[]).unwrap().unwrap();
        assert_eq!(first.trial_id, second.trial_id);
        assert_ne!(first.attempt_id, second.attempt_id);
        record(&mut run, &second, offline()).unwrap();
        assert!(!retry_permitted(
            &run.plan,
            &first.assignment_key,
            &run.jobs[0].trials[0],
        ));
        assert_eq!(run.status, State::Error);
        assert_eq!(run.jobs[0].trials[0].attempts.len(), 2);
        assert!(admit(&mut run, &[]).unwrap().is_none());
    }

    #[test]
    fn never_automatically_retry_writes_observed_answers_or_uncertainty() {
        for (method, obs) in [
            ("POST", offline()),
            (
                "GET",
                Observation {
                    state: ObservationState::Uncertain,
                    ..offline()
                },
            ),
            (
                "GET",
                Observation {
                    http_status: Some(502),
                    ..offline()
                },
            ),
            (
                "GET",
                Observation {
                    state: ObservationState::Completed,
                    ..offline()
                },
            ),
            (
                "GET",
                Observation {
                    data: serde_json::Value::Null,
                    ..offline()
                },
            ),
        ] {
            let mut run = retrieval(method);
            let work = admit(&mut run, &[]).unwrap().unwrap();
            record(&mut run, &work, obs).unwrap();
            assert!(run.status.terminal());
            assert!(admit(&mut run, &[]).unwrap().is_none());
        }
    }
}
