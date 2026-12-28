use super::work::{active, pending};
use airstrike_model::{Job, Observation, ObservationState, Run, State};
use chrono::Utc;

/// Advance the job and any open attempt together. A finished attempt stays
/// immutable when the job queues another trial or pauses between trials.
pub(super) fn transition(job: &mut Job, status: State, reason: &str) {
    let end = status.terminal().then(Utc::now);
    if let Some(attempt) = job
        .trials
        .iter_mut()
        .filter_map(|trial| trial.attempts.last_mut())
        .find(|attempt| !attempt.status.terminal())
    {
        attempt.status = status;
        attempt.reason = reason.into();
        attempt.finished_at = end;
    }
    job.status = status;
    job.reason = reason.into();
    job.finished_at = end;
    if status.terminal() {
        job.held = false;
    }
}

pub(super) fn settle(run: &mut Run) {
    let any = |state| run.jobs.iter().any(|job| job.status == state);
    if run.jobs.iter().all(|job| job.status.terminal()) {
        run.status = if run.status == State::Aborting
            || run.jobs.iter().all(|j| j.status == State::Aborted)
        {
            State::Aborted
        } else if any(State::Error) {
            State::Error
        } else if any(State::Blocked) {
            State::Blocked
        } else {
            State::Finished
        };
        run.finished_at.get_or_insert_with(Utc::now);
    } else if run.status == State::Stopping && !run.jobs.iter().any(|job| active(job.status)) {
        run.status = State::Stopped;
    }
    run.assessment = crate::evaluator::assess(run);
}

/// Close admission permanently at a resource or evidence cutoff. Allow
/// already admitted work to return receipts without launching another step.
pub fn block_remaining(run: &mut Run, reason: &str) -> Result<(), String> {
    if reason.trim().is_empty() || reason.len() > 1024 {
        return Err("A concise reason is required for closing admission".into());
    }
    if run.status.terminal() {
        return Ok(());
    }
    let detail = format!("No further dispatches. {reason}");
    for job in &mut run.jobs {
        let next = match job.status {
            State::Running | State::Stopping => State::Stopping,
            State::Queued | State::Stopped => State::Blocked,
            _ => continue,
        };
        job.cutoff = true;
        transition(job, next, &detail);
    }
    settle(run);
    Ok(())
}

/// Fence unreconciled intents after a scheduler takeover. The new holder
/// should submit any verified receipts before calling this function.
pub fn recover(run: &mut Run) -> Result<(), String> {
    let outstanding = pending(run)?;
    if outstanding.is_empty() {
        return Ok(());
    }
    let reason =
        "Worker receipt unavailable after scheduler takeover. Verify ownership before reuse";
    for work in outstanding {
        let job = run
            .jobs
            .iter_mut()
            .find(|j| j.id == work.job_id)
            .ok_or("Unknown job")?;
        let attempt = job
            .trials
            .iter_mut()
            .filter_map(|trial| trial.attempts.last_mut())
            .find(|a| a.id == work.attempt_id)
            .ok_or("Unknown attempt")?;
        attempt.observations.push(Observation {
            step: work.step.key,
            state: ObservationState::Uncertain,
            message: reason.into(),
            observed_at: Utc::now(),
            ..Default::default()
        });
        job.quarantined = true;
        let status = if job.status == State::Aborting {
            State::Aborted
        } else {
            State::Error
        };
        transition(job, status, reason);
    }
    settle(run);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::execution::example;
    use airstrike_model::Attempt;

    #[test]
    fn takeover_quarantines_only_unresolved_dispatches_once() {
        let mut run = example(&["check"], 3, 1);
        run.status = State::Running;
        for (job, status) in run.jobs.iter_mut().zip([State::Running, State::Aborting]) {
            job.host = "test".into();
            job.status = status;
            job.trials[0].attempts.push(Attempt {
                status,
                ..Default::default()
            });
        }
        recover(&mut run).unwrap();
        assert_eq!(run.jobs[0].status, State::Error);
        assert_eq!(run.jobs[1].status, State::Aborted);
        assert_eq!(run.jobs[2].status, State::Queued);
        assert!(run.jobs[..2].iter().all(|j| j.quarantined));
        assert!(!run.jobs[2].quarantined);
        let lost = &run.jobs[0].trials[0].attempts[0].observations[0];
        assert_eq!(lost.step, "check");
        assert_eq!(lost.state, ObservationState::Uncertain);
        let previous = run.clone();
        recover(&mut run).unwrap();
        assert_eq!(run, previous);
    }

    #[test]
    fn assessment_tracks_active_steps_and_recovered_errors() {
        use crate::{
            execution::{admit, create},
            planner::plan_digest,
        };
        use airstrike_model::{Behavior, PlannedCheck, Verdict};
        let mut plan = example(&["check"], 1, 1).plan;
        plan.definition.behaviors.push(Behavior::default());
        plan.assignments[0].checks.push(PlannedCheck {
            step: "check".into(),
            ..Default::default()
        });
        plan.digest = plan_digest(&plan);
        let mut run = create(plan, "author").unwrap();
        assert_eq!(run.assessment.checks[0].verdict, Verdict::NotRun);
        admit(&mut run, &[]).unwrap();
        assert_eq!(run.assessment.checks[0].verdict, Verdict::Running);
        recover(&mut run).unwrap();
        assert_eq!(run.assessment.checks[0].verdict, Verdict::Error);
        assert_eq!(run.assessment, crate::evaluator::assess(&run));
    }

    #[test]
    fn cutoff_preserves_the_current_receipt_and_blocks_remaining_steps() {
        use crate::execution::{admit, record};
        let mut run = example(&["one", "two"], 2, 1);
        let work = admit(&mut run, &[]).unwrap().unwrap();
        block_remaining(&mut run, "Evidence storage unavailable").unwrap();
        let mut run: Run = serde_json::from_value(serde_json::to_value(run).unwrap()).unwrap();
        assert!(run.jobs.iter().all(|job| job.cutoff));
        assert_eq!(run.jobs[1].status, State::Blocked);
        assert_eq!(run.jobs[0].status, State::Stopping);
        // Display text cannot grant or revoke authority to execute.
        run.jobs[0].reason = "Evidence storage unavailable".into();
        assert!(admit(&mut run, &[]).unwrap().is_none());
        record(
            &mut run,
            &work,
            Observation {
                step: "one".into(),
                exit_code: Some(0),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(run.status, State::Blocked);
        assert_eq!(run.jobs[0].trials[0].attempts[0].observations.len(), 1);
        assert!(run.jobs[0].reason.contains("Evidence storage unavailable"));
        assert!(admit(&mut run, &[]).unwrap().is_none());
    }
}
