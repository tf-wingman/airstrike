use super::lifecycle::{CUTOFF, settle, transition};
use super::work::{BUILD, FIXTURE, Work, active, intent, step_at};
use crate::evaluator;
use airstrike_model::{
    Assignment, Attempt, Job, Observation, ObservationState, Plan, Run, State, TestCase,
};
use chrono::Utc;

/// Append one receipt to its exact admitted step. An acknowledgment lost
/// after commit can be retried without changing evidence or resampling.
pub fn record(run: &mut Run, work: &Work, observation: Observation) -> Result<(), String> {
    if run.id != work.run_id || observation.step != work.step.key {
        return Err("Receipt identifies a different run or step".into());
    }
    let job = run
        .jobs
        .iter_mut()
        .find(|j| j.id == work.job_id && j.assignment_key == work.assignment_key)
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
        return if prior == &observation {
            Ok(())
        } else {
            Err("Conflicting receipt for a completed step".into())
        };
    }
    if !active(job.status) || intent(&run.plan, run.id, job)? != *work {
        return Err("Receipt does not match the active dispatch".into());
    }

    let status = outcome(job, &observation);
    let attempt = job.trials[trial]
        .attempts
        .last_mut()
        .ok_or("Missing admitted attempt")?;
    attempt.observations.push(observation);
    if let Some((state, reason)) = status {
        let may_retry = state == State::Error && job.status == State::Running && !job.quarantined;
        transition(job, state, &reason);
        if may_retry && super::retry::authorized(&run.plan, &job.assignment_key, &job.trials[trial])
        {
            transition(
                job,
                State::Queued,
                "Retry authorized by the accepted recovery procedure",
            );
        }
    } else {
        advance(&run.plan, job, trial)?;
    }
    settle(run);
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
    if job.status == State::Stopping && job.reason.starts_with(CUTOFF) {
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
        let missing = step.requires.iter().find(|key| {
            let source = case.steps.iter().find(|s| s.key == **key);
            let receipt = attempt.observations.iter().find(|o| o.step == **key);
            !source
                .zip(receipt)
                .is_some_and(|(s, o)| evaluator::step_passed(plan, assignment, s, o))
        });
        let Some(key) = missing else {
            return true;
        };
        attempt.observations.push(Observation {
            step: step.key,
            state: ObservationState::Blocked,
            message: format!("Missing verified output from step {key}"),
            observed_at: Utc::now(),
            ..Default::default()
        });
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::execution::{admit, example};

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
