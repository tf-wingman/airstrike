use super::work::step_at;
use crate::{evaluator, planner, validation};
use airstrike_model::{Assignment, Attempt, Labels, Observation, Plan, Step, Task, TestCase};
use std::collections::BTreeMap;

/// Check every prerequisite, but only forward explicitly referenced stdout.
/// The caller supplies just the current attempt. No fallback to prior samples.
pub(super) fn capture(
    plan: &Plan,
    assignment: &Assignment,
    case: &TestCase,
    selected: &[usize],
    attempt: &Attempt,
    step: &Step,
) -> Result<Labels, String> {
    let requested =
        planner::step_inputs(step).map_err(|_| "Invalid reference to a previous step output")?;
    let mut outputs = Labels::new();
    if step.requires.is_empty() {
        return Ok(outputs);
    }

    // Index just the required keys. A wide dependency graph must not rescan
    // every observation for each edge during admission and recovery.
    let mut receipts: BTreeMap<_, _> = step.requires.iter().map(|k| (k.as_str(), None)).collect();
    for (index, obs) in attempt.observations.iter().enumerate() {
        if let Some(slot) = receipts.get_mut(obs.step.as_str())
            && slot.replace((index, obs)).is_some()
        {
            return Err("Duplicate receipts for a required step".into());
        }
    }
    let mut remaining = planner::MAX_STEP_INPUT_BYTES;
    for (key, receipt) in receipts {
        let verified = receipt.and_then(|(index, obs)| {
            let source = step_at(case, selected, index)?;
            evaluator::step_passed(plan, assignment, &source, obs).then_some((source, obs))
        });
        let Some((source, obs)) = verified else {
            return Err(format!("Missing verified output from step {key}"));
        };
        if !requested.contains(key) {
            continue;
        }
        if !complete(&source.task, obs) || obs.stdout.len() > planner::MAX_STEP_OUTPUT_BYTES {
            return Err(format!(
                "Step {key} cannot supply a complete, bounded response"
            ));
        }
        remaining = remaining
            .checked_sub(obs.stdout.len())
            .ok_or("Required responses exceed the step input limit")?;
        outputs.insert(key.to_owned(), obs.stdout.clone());
    }
    planner::validate_outputs(&outputs)?;
    Ok(outputs)
}

fn complete(task: &Task, obs: &Observation) -> bool {
    validation::step_output_allowed(task)
        && match task {
            Task::Agent { .. } => obs.exit_code == Some(0) && obs.http_status.is_none(),
            Task::Http { .. } => {
                matches!(obs.http_status, Some(200..=299)) && obs.exit_code.is_none()
            }
            _ => false,
        }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::execution::{admit, example, pending, record};
    use airstrike_model::{ObservationState, Run, State};

    fn scenario(trials: u32) -> Run {
        let mut run = example(&["read", "choose", "post", "cleanup"], 1, trials);
        let steps = &mut run.plan.definition.cases[0].steps;
        steps[0].task = Task::Http {
            url: "https://example.org".into(),
            method: "GET".into(),
            body: String::new(),
        };
        steps[1].requires = vec!["read".into()];
        steps[1].task = Task::Agent {
            agent: "driver".into(),
            goal: "Choose a follow-up to {{step:read.stdout}}".into(),
            rationale: "Adapt to the previous reply".into(),
        };
        steps[2].requires = vec!["read".into(), "choose".into()];
        steps[2].task = Task::Http {
            url: "https://example.org".into(),
            method: "POST".into(),
            body: r#"{"message":"{{step:choose.stdout}}"}"#.into(),
        };
        run
    }

    fn response(step: &str, stdout: &str) -> Observation {
        let http = matches!(step, "read" | "post");
        Observation {
            step: step.into(),
            http_status: http.then_some(200),
            exit_code: (!http).then_some(0),
            stdout: stdout.into(),
            ..Default::default()
        }
    }

    #[test]
    fn recover_exact_requested_bytes_per_trial_and_reject_tampered_work() {
        let mut run = scenario(2);
        run.plan.definition.cases[0].fixture = "reset".into();
        for (read, choice) in [("one", "first"), (" \n{{name}}\t", "{{step:read.stdout}}")] {
            for (key, input, reply) in [
                ("_fixture", None, "private"),
                ("read", None, read),
                ("choose", Some(("read", read)), choice),
                ("post", Some(("choose", choice)), "accepted"),
                ("cleanup", None, ""),
            ] {
                let work = admit(&mut run, &[]).unwrap().unwrap();
                assert_eq!(work.step.key, key);
                let expected: Labels = input
                    .into_iter()
                    .map(|(k, v)| (k.into(), v.into()))
                    .collect();
                assert_eq!(work.outputs, expected);
                let restored = serde_json::from_slice(&serde_json::to_vec(&run).unwrap()).unwrap();
                assert_eq!(pending(&restored).unwrap(), std::slice::from_ref(&work));
                if key == "post" {
                    assert_eq!(work.step, run.plan.definition.cases[0].steps[2]);
                    let mut altered = work.clone();
                    altered.outputs.insert("choose".into(), "other".into());
                    assert!(record(&mut run, &altered, response(key, reply)).is_err());
                }
                record(&mut run, &work, response(key, reply)).unwrap();
            }
        }
        assert_eq!(run.status, State::Finished);
    }

    #[test]
    fn unusable_evidence_blocks_consumers_without_revealing_text_or_preventing_cleanup() {
        for text in [" ", "[ReDaCtEd]", "hidden\0value", &"é".repeat(4097)] {
            let mut run = scenario(1);
            let read = admit(&mut run, &[]).unwrap().unwrap();
            record(&mut run, &read, response("read", text)).unwrap();
            let cleanup = admit(&mut run, &[]).unwrap().unwrap();
            assert_eq!(cleanup.step.key, "cleanup");
            assert!(cleanup.outputs.is_empty());
            let evidence = &run.jobs[0].trials[0].attempts[0].observations;
            assert_eq!(evidence.len(), 3);
            for obs in &evidence[1..] {
                assert_eq!(obs.state, ObservationState::Blocked);
                assert!(obs.stdout.is_empty());
                assert!(text.trim().is_empty() || !obs.message.contains(text));
            }
        }
    }

    #[test]
    fn require_one_successful_receipt_at_the_accepted_position_in_this_attempt() {
        let run = scenario(1);
        let plan = &run.plan;
        let assignment = &plan.assignments[0];
        let case = &plan.definition.cases[0];
        let selected = planner::active_steps(assignment, case);
        let read = response("read", "reply");
        let consumer = &case.steps[1];
        for observations in [
            vec![],
            vec![read.clone(), read.clone()],
            vec![response("choose", "other"), read.clone()],
            vec![Observation {
                http_status: Some(503),
                ..read.clone()
            }],
            vec![Observation {
                state: ObservationState::Error,
                ..read.clone()
            }],
            vec![Observation {
                http_status: None,
                exit_code: Some(0),
                ..read
            }],
        ] {
            let attempt = Attempt {
                observations,
                ..Default::default()
            };
            assert!(capture(plan, assignment, case, &selected, &attempt, consumer).is_err());
        }
    }
}
