use super::lifecycle::{settle, transition};
use super::work::{BUILD, FIXTURE, Work, active, intent, step_at};
use airstrike_model::{
    Assignment, Attempt, Job, Observation, ObservationState, Plan, Run, State, TestCase,
};
use chrono::Utc;
use std::collections::BTreeMap;

/// Append one receipt to its exact admitted step. An acknowledgment lost
/// after commit can be retried without changing evidence or resampling.
pub fn record(run: &mut Run, work: &Work, observation: Observation) -> Result<(), String> {
    if let Some((index, trial)) = validate(run, work, &observation)? {
        append(&run.plan, &mut run.jobs[index], trial, observation)?;
        settle(run);
    }
    Ok(())
}

/// Validate the whole group against one pre-commit snapshot. Accept exact
/// redeliveries once, then advance jobs in roster order and assess once.
/// The caller persists the result in one leased run update.
pub fn record_many(run: &mut Run, receipts: Vec<(&Work, Observation)>) -> Result<(), String> {
    let mut staged = BTreeMap::new();
    for (work, observation) in receipts {
        let Some((index, trial)) = validate(run, work, &observation)? else {
            continue;
        };
        if let Some((_, prior)) = staged.get(&index) {
            if prior != &observation {
                return Err("Conflicting receipts for one dispatch".into());
            }
        } else {
            staged.insert(index, (trial, observation));
        }
    }
    if staged.is_empty() {
        return Ok(());
    }
    for (index, (trial, observation)) in staged {
        append(&run.plan, &mut run.jobs[index], trial, observation)?;
    }
    settle(run);
    Ok(())
}

fn validate(
    run: &Run,
    work: &Work,
    observation: &Observation,
) -> Result<Option<(usize, usize)>, String> {
    if run.id != work.run_id || observation.step != work.step.key {
        return Err("Receipt identifies a different run or step".into());
    }
    let (index, job) = run
        .jobs
        .iter()
        .enumerate()
        .find(|(_, j)| j.id == work.job_id && j.assignment_key == work.assignment_key)
        .ok_or("Unknown job for receipt")?;
    let trial = job
        .trials
        .iter()
        .position(|t| t.id == work.trial_id)
        .ok_or("Unknown trial for receipt")?;
    let attempt = job.trials[trial]
        .attempts
        .iter()
        .find(|a| a.id == work.attempt_id)
        .ok_or("Unknown attempt for receipt")?;
    if let Some(prior) = attempt
        .observations
        .iter()
        .find(|o| o.step == observation.step)
    {
        return if prior == observation {
            Ok(None)
        } else {
            Err("Conflicting receipt for a completed step".into())
        };
    }
    if !active(job.status) || intent(&run.plan, run.id, job)? != *work {
        return Err("Receipt does not match the active dispatch".into());
    }
    Ok(Some((index, trial)))
}

fn append(
    plan: &Plan,
    job: &mut Job,
    trial: usize,
    observation: Observation,
) -> Result<(), String> {
    let status = outcome(job, &observation);
    let attempt = job.trials[trial]
        .attempts
        .last_mut()
        .ok_or("Missing admitted attempt")?;
    attempt.observations.push(observation);
    if let Some((state, reason)) = status {
        let may_retry = state == State::Error
            && job.status == State::Running
            && !job.quarantined
            && !job.cutoff;
        transition(job, state, &reason);
        if may_retry && super::retry::authorized(plan, &job.assignment_key, &job.trials[trial]) {
            transition(
                job,
                State::Queued,
                "Retry authorized by the accepted recovery procedure",
            );
        }
    } else {
        advance(plan, job, trial)?;
    }
    Ok(())
}

fn outcome(job: &mut Job, observation: &Observation) -> Option<(State, String)> {
    if observation.state == ObservationState::Uncertain {
        job.quarantined = true;
    }
    let (state, reason) = match observation.state {
        _ if job.status == State::Aborting => (State::Aborted, "Aborted by operator"),
        ObservationState::Aborted => (State::Aborted, "Worker interrupted"),
        ObservationState::Blocked => (State::Blocked, "Worker prerequisite unavailable"),
        ObservationState::Error => (State::Error, "Worker failed to collect evidence"),
        ObservationState::Uncertain => (State::Error, "Unknown effects require verification"),
        ObservationState::Completed
            if matches!(observation.step.as_str(), BUILD | FIXTURE)
                && observation.exit_code != Some(0) =>
        {
            (State::Blocked, "Preparation command did not succeed")
        }
        ObservationState::Completed => return None,
    };
    let detail = if observation.message.is_empty() {
        reason.to_owned()
    } else {
        format!(
            "{reason}. {}",
            observation.message.chars().take(512).collect::<String>()
        )
    };
    Some((state, detail))
}

fn advance(plan: &Plan, job: &mut Job, trial: usize) -> Result<(), String> {
    let assignment = plan
        .assignments
        .iter()
        .find(|a| a.key == job.assignment_key)
        .ok_or("Missing accepted assignment")?;
    let case = plan
        .definition
        .cases
        .iter()
        .find(|c| c.key == assignment.case)
        .ok_or("Missing accepted case")?;
    let attempt = job.trials[trial]
        .attempts
        .last_mut()
        .ok_or("Missing admitted attempt")?;
    if !next_step(plan, assignment, case, attempt) {
        attempt.status = State::Finished;
        attempt.finished_at = Some(Utc::now());
        attempt.reason.clear();
        if trial + 1 == job.trials.len() {
            transition(job, State::Finished, "");
            return Ok(());
        }
    }
    if job.cutoff {
        let reason = job.reason.clone();
        transition(job, State::Blocked, &reason);
    } else if job.status == State::Stopping {
        transition(job, State::Stopped, "Stopped at a step boundary");
    } else {
        transition(job, State::Queued, "");
    }
    Ok(())
}

// Unsatisfied data dependencies block just their consumers. Independent
// observations, including cleanup witnesses, stay eligible.
fn next_step(plan: &Plan, assignment: &Assignment, case: &TestCase, attempt: &mut Attempt) -> bool {
    let selected = crate::planner::active_steps(assignment, case);
    while let Some(step) = step_at(case, &selected, attempt.observations.len()) {
        let Err(message) =
            super::inputs::capture(plan, assignment, case, &selected, attempt, &step)
        else {
            return true;
        };
        attempt.observations.push(Observation {
            step: step.key.clone(),
            state: ObservationState::Blocked,
            message,
            observed_at: Utc::now(),
            ..Default::default()
        });
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::execution::{admit, control, example};
    use airstrike_model::{Behavior, CommandKind, Control, PlannedCheck};

    fn parallel() -> (Run, Vec<Work>) {
        let mut plan = example(&["check", "cleanup"], 3, 1).plan;
        plan.definition.hosts[0].parallelism = 3;
        plan.definition.behaviors.push(Behavior::default());
        for assignment in &mut plan.assignments {
            assignment.checks.push(PlannedCheck {
                step: "check".into(),
                ..Default::default()
            });
        }
        plan.digest = crate::planner::plan_digest(&plan);
        let mut run = crate::execution::create(plan, "operator").unwrap();
        let work = (0..3)
            .map(|_| admit(&mut run, &[]).unwrap().unwrap())
            .collect();
        (run, work)
    }

    fn reply(state: ObservationState) -> Observation {
        Observation {
            step: "check".into(),
            state,
            exit_code: Some(0),
            ..Default::default()
        }
    }

    #[test]
    fn invalid_group_never_partially_commits_and_redelivery_counts_once() {
        let (mut run, work) = parallel();
        let ok = reply(ObservationState::Completed);
        let before = run.clone();
        let mut forged = work[1].clone();
        forged.host = "other".into();
        for last in [
            (&forged, ok.clone()),
            (&work[0], reply(ObservationState::Error)),
        ] {
            assert!(record_many(&mut run, vec![(&work[0], ok.clone()), last]).is_err());
            assert_eq!(run, before);
        }
        let group = vec![(&work[0], ok.clone()), (&work[0], ok)];
        record_many(&mut run, group.clone()).unwrap();
        assert_eq!(run.jobs[0].trials[0].attempts[0].observations.len(), 1);
        let saved = run.clone();
        record_many(&mut run, group).unwrap();
        record_many(&mut run, Vec::new()).unwrap();
        assert_eq!(run, saved);
    }

    #[test]
    fn reverse_delivery_during_stop_matches_individual_receipts() {
        let (mut run, work) = parallel();
        let stop = Control {
            revision: run.revision,
            command: CommandKind::Stop,
            ..Default::default()
        };
        control(&mut run, &stop, "operator").unwrap();
        let group = vec![
            (&work[2], reply(ObservationState::Uncertain)),
            (&work[1], reply(ObservationState::Blocked)),
            (&work[0], reply(ObservationState::Completed)),
        ];
        let mut single = run.clone();
        for (work, obs) in &group {
            record(&mut single, work, obs.clone()).unwrap();
        }
        record_many(&mut run, group).unwrap();
        assert_eq!(run.status, State::Stopped);
        assert_eq!(run.jobs[0].status, State::Stopped);
        assert_eq!(run.jobs[1].status, State::Blocked);
        assert_eq!(run.jobs[2].status, State::Error);
        assert!(run.jobs[2].quarantined);
        assert_eq!(run.revision, stop.revision);
        assert_eq!(run.assessment, single.assessment);
        assert_eq!(run.assessment, crate::evaluator::replay(&run).unwrap());
    }

    #[test]
    fn duplicate_delivery_never_counts_as_a_second_sample() {
        let mut run = example(&["check"], 1, 2);
        let work = admit(&mut run, &[]).unwrap().unwrap();
        let mut observation = Observation {
            step: "check".into(),
            exit_code: Some(0),
            ..Default::default()
        };
        record(&mut run, &work, observation.clone()).unwrap();
        let next = admit(&mut run, &[]).unwrap().unwrap();
        assert_ne!(work.trial_id, next.trial_id);
        assert_ne!(work.attempt_id, next.attempt_id);
        let before = run.clone();
        record(&mut run, &work, observation.clone()).unwrap();
        observation.exit_code = Some(1);
        assert!(record(&mut run, &work, observation.clone()).is_err());
        assert_eq!(run, before);
        record(&mut run, &next, observation).unwrap();
        assert_eq!(run.status, State::Finished);
    }

    #[test]
    fn missing_output_blocks_dependents_but_preserves_independent_steps() {
        let mut run = example(&["open", "write", "verify", "close"], 1, 1);
        let steps = &mut run.plan.definition.cases[0].steps;
        steps[1].requires.push("open".into());
        steps[2].requires.push("write".into());
        let open = admit(&mut run, &[]).unwrap().unwrap();
        record(
            &mut run,
            &open,
            Observation {
                step: "open".into(),
                exit_code: Some(1),
                ..Default::default()
            },
        )
        .unwrap();
        let close = admit(&mut run, &[]).unwrap().unwrap();
        assert_eq!(close.step.key, "close");
        assert_eq!(open.attempt_id, close.attempt_id);
        let observations = &run.jobs[0].trials[0].attempts[0].observations;
        assert_eq!(observations.len(), 3);
        assert!(
            observations[1..]
                .iter()
                .all(|o| o.state == ObservationState::Blocked)
        );
    }
}
