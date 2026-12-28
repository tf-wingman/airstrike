use super::{compare, history, outcome};
use airstrike_model::*;
use std::collections::BTreeMap;

fn pending(job: &Job, attempt: Option<&Attempt>, current: bool) -> CheckResult {
    let status = attempt.map_or(job.status, |a| a.status);
    if status == State::Error {
        let earlier = attempt.and_then(|a| {
            a.observations.iter().find(|o| {
                matches!(
                    o.state,
                    ObservationState::Error | ObservationState::Uncertain
                )
            })
        });
        if attempt.is_none() || earlier.is_some() {
            let reason = earlier.map_or_else(
                || format!("Job ended before this trial. {}", job.reason),
                |o| format!("Blocked by step {}. {}", o.step, o.message),
            );
            return CheckResult {
                verdict: Verdict::Blocked,
                reason: outcome::excerpt(reason.trim()),
                ..Default::default()
            };
        }
    }
    let active = current
        && attempt.is_some_and(|a| {
            matches!(a.status, State::Running | State::Stopping | State::Aborting)
        });
    let (verdict, explanation) = if active {
        (Verdict::Running, "Awaiting observation")
    } else {
        match status {
            State::Blocked => (Verdict::Blocked, "A prerequisite was unavailable"),
            State::Error => (Verdict::Error, "The executor could not obtain evidence"),
            State::Finished => (Verdict::Error, "Missing evidence after completion"),
            State::Aborted => (Verdict::NotRun, "Aborted before this step"),
            State::Stopped => (Verdict::NotRun, "Stopped before this step"),
            _ => (Verdict::NotRun, "Awaiting dispatch"),
        }
    };
    let reason = attempt
        .map(|a| a.reason.as_str())
        .filter(|s| !s.is_empty())
        .or_else(|| (!job.reason.is_empty()).then_some(job.reason.as_str()))
        .unwrap_or(explanation);
    CheckResult {
        verdict,
        reason: outcome::excerpt(reason),
        ..Default::default()
    }
}

fn error(reason: &str) -> CheckResult {
    CheckResult {
        verdict: Verdict::Error,
        reason: reason.to_owned(),
        ..Default::default()
    }
}

/// Replay one record per planned check and trial, even without a receipt.
/// Counts and decisions are derived separately from this history.
pub fn checks(run: &Run) -> Result<Vec<CheckResult>, String> {
    checks_for(&run.plan, &run.jobs)
}

/// Can the recorded evidence decide every comparison in this proposal?
/// A failed comparison is a decision. Missing or invalid evidence is not.
/// The caller separately validates authority and unchanged operations.
pub fn can_evaluate(run: &Run, candidate: &Plan) -> bool {
    !candidate.truncated
        && !run.target_id.is_nil()
        && run.target_id == run.plan.target_id
        && candidate.target_id == run.target_id
        && checks_for(candidate, &run.jobs)
            .is_ok_and(|checks| !checks.is_empty() && checks.iter().all(|c| c.verdict.evaluated()))
}

fn checks_for(plan: &Plan, recorded: &[Job]) -> Result<Vec<CheckResult>, String> {
    crate::planner::check_limits(plan)?;
    let definition = &plan.definition;
    let behaviors = definition
        .behaviors
        .iter()
        .map(|b| (b.key.as_str(), b))
        .collect::<BTreeMap<_, _>>();
    let cases = definition
        .cases
        .iter()
        .map(|c| (c.key.as_str(), c))
        .collect::<BTreeMap<_, _>>();
    let mut jobs = BTreeMap::new();
    for job in recorded {
        jobs.entry(job.assignment_key.as_str())
            .and_modify(|entry| *entry = None)
            .or_insert(Some(job));
    }
    let mut results = Vec::new();
    let mut patterns = compare::Patterns::default();
    for assignment in &plan.assignments {
        let case = cases
            .get(assignment.case.as_str())
            .ok_or("Unknown case in accepted plan")?;
        let setup = usize::from(!case.build.is_empty()) + usize::from(!case.fixture.is_empty());
        let steps: BTreeMap<_, _> = crate::planner::active_steps(assignment, case)
            .into_iter()
            .enumerate()
            .map(|(position, index)| {
                let step = &case.steps[index];
                (step.key.as_str(), (step, position + setup))
            })
            .collect();
        let job = jobs.get(assignment.key.as_str()).copied().flatten();
        let trials = job
            .map(|job| history::trials(job, assignment.trials))
            .unwrap_or_default();
        for ordinal in 1..=assignment.trials {
            let trial = trials
                .get(&ordinal)
                .copied()
                .unwrap_or(Err("Missing job or trial"));
            let attempt = trial.and_then(history::attempt);
            let receipts = attempt
                .ok()
                .flatten()
                .map(history::receipts)
                .unwrap_or_default();
            for check in &assignment.checks {
                let behavior = behaviors.get(check.behavior.as_str()).copied();
                let observed =
                    attempt.and_then(|_| receipts.get(check.step.as_str()).copied().transpose());
                let mut result = match (observed, behavior, job, steps.get(check.step.as_str())) {
                    (Err(reason), _, _, _) => error(reason),
                    (_, None, _, _) => error("Missing behavior in the plan"),
                    (_, _, _, None) => error("Missing step in the plan"),
                    (Ok(Some(obs)), Some(behavior), _, Some((step, _))) => outcome::observed(
                        definition,
                        &assignment.config,
                        step,
                        behavior,
                        obs,
                        &mut patterns,
                    ),
                    (Ok(None), _, Some(job), Some((_, position))) => {
                        pending(job, attempt.ok().flatten(), receipts.len() == *position)
                    }
                    (_, _, None, _) => error("Missing or conflicting jobs"),
                };
                if result.expected.is_empty()
                    && let Some(behavior) = behavior
                    && let Ok(matcher) = compare::resolve(&behavior.check, &assignment.config)
                {
                    result.expected = outcome::expected(&matcher);
                }
                result.trial_id = trial.map(|t| t.id).unwrap_or_default();
                result.attempt_id = attempt.ok().flatten().map(|a| a.id);
                result.key.clone_from(&check.key);
                result.step.clone_from(&check.step);
                result.behavior.clone_from(&check.behavior);
                result.assignment_key.clone_from(&assignment.key);
                results.push(result);
            }
        }
    }
    Ok(results)
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn a_candidate_needs_available_fields_on_the_same_target() {
        use crate::execution::{admit, create, record};
        let detail: TargetDetail = serde_json::from_value(serde_json::json!({
            "target": {"id": Uuid::now_v7()},
            "definition": {
                "hosts":[{"key":"test","binding":"local","test":true}],
                "actions":[{"key":"open"}],
                "behaviors":[{"key":"accepted","action":"open",
                    "check":{"field":"http_status","value":"200"}}],
                "cases":[{"key":"page","steps":[{
                    "key":"reply","action":"open","behaviors":["accepted"],
                    "task":{"kind":"http","url":"https://example.org"}
                }]}]
            }
        }))
        .unwrap();
        let plan = crate::planner::compile(&detail, &Default::default()).unwrap();
        let mut run = create(plan, "Coordinator").unwrap();
        let work = admit(&mut run, &[]).unwrap().unwrap();
        record(
            &mut run,
            &work,
            Observation {
                step: "reply".into(),
                http_status: Some(200),
                ..Default::default()
            },
        )
        .unwrap();

        let mut proposal = run.plan.clone();
        proposal.definition.behaviors[0].check.value = "201".into();
        assert!(can_evaluate(&run, &proposal));
        proposal.definition.behaviors[0].check.field = Field::ExitCode;
        assert!(!can_evaluate(&run, &proposal));
        proposal.definition.behaviors[0].check.field = Field::HttpStatus;
        proposal.target_id = Uuid::now_v7();
        assert!(!can_evaluate(&run, &proposal));
        assert_eq!(run.assessment.verdict, Verdict::Pass);
        proposal.assignments[0].checks.clear();
        proposal.target_id = run.target_id;
        assert!(!can_evaluate(&run, &proposal));
    }

    #[test]
    fn one_worker_error_blocks_later_steps_and_trials() {
        let job = Job {
            status: State::Error,
            ..Default::default()
        };
        let attempt = Attempt {
            status: State::Error,
            observations: vec![Observation {
                state: ObservationState::Uncertain,
                step: "open".into(),
                message: "Worker disconnected".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let later = pending(&job, Some(&attempt), false);
        assert_eq!(later.verdict, Verdict::Blocked);
        assert!(later.reason.contains("open"));
        assert!(later.reason.contains("Worker disconnected"));
        assert_eq!(pending(&job, None, true).verdict, Verdict::Blocked);
    }

    #[test]
    fn started_steps_are_distinct_from_later_unstarted_work() {
        let mut run = Run::default();
        let steps = ["one", "two"].map(|key| Step {
            key: key.into(),
            ..Default::default()
        });
        run.plan.definition.behaviors.push(Behavior {
            check: Matcher {
                field: Field::Stdout,
                value: "{{message}}".into(),
                ..Default::default()
            },
            ..Default::default()
        });
        run.plan.assignments.push(Assignment {
            trials: 1,
            config: Labels::from([("message".into(), "ready".into())]),
            checks: steps
                .iter()
                .map(|s| PlannedCheck {
                    step: s.key.clone(),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        });
        run.plan.definition.cases.push(TestCase {
            steps: steps.into(),
            ..Default::default()
        });
        run.plan.definition.cases[0].steps.insert(
            0,
            Step {
                key: "outside-selection".into(),
                behaviors: vec!["other".into()],
                ..Default::default()
            },
        );
        let mut job = Job {
            status: State::Running,
            ..Default::default()
        };
        let attempt = Attempt {
            id: Uuid::now_v7(),
            ordinal: 1,
            status: State::Running,
            ..Default::default()
        };
        job.trials.push(Trial {
            id: Uuid::now_v7(),
            ordinal: 1,
            attempts: vec![attempt],
        });
        run.jobs.push(job);
        let results = checks(&run).unwrap();
        assert_eq!(results[0].verdict, Verdict::Running);
        assert_eq!(results[1].verdict, Verdict::NotRun);
        assert_eq!(results[1].expected, "stdout equals ready");
        run.jobs[0].trials[0].attempts[0].status = State::Finished;
        assert_eq!(checks(&run).unwrap()[0].verdict, Verdict::Error);
        run.jobs[0].trials.clear();
        assert_eq!(checks(&run).unwrap()[1].verdict, Verdict::Error);
    }
}
