use super::create;
use super::lifecycle::{settle, transition};
use super::work::active;
use crate::planner;
use airstrike_model::{CommandKind, Control, Job, Run, State};

/// Apply an operator command to the locked run. The storage transaction owns
/// revision increments and inserts returned successors without editing history.
pub fn control(run: &mut Run, request: &Control, actor: &str) -> Result<Option<Run>, String> {
    if request.revision != run.revision {
        return Err("The run changed. Refresh it before applying a command".into());
    }
    let index = request
        .job_id
        .map(|id| {
            run.jobs
                .iter()
                .position(|job| job.id == id)
                .ok_or("Unknown job in this run")
        })
        .transpose()?;
    let state = index.map_or(run.status, |i| run.jobs[i].status);
    let ready = matches!(run.status, State::Running | State::Queued);
    match request.command {
        CommandKind::Retry | CommandKind::Rerun if state.terminal() => {
            // A manual retry after the accepted recovery policy finishes is
            // always a new sample. Its parent's evidence remains authoritative.
            if !ready && !run.status.terminal() {
                return Err("Resume or finish the run before requesting another launch".into());
            }
            if index.is_some() && run.plan.digest != planner::plan_digest(&run.plan) {
                return Err("The accepted plan changed".into());
            }
            let plan = match index {
                Some(i) => planner::subset(&run.plan, &run.jobs[i].assignment_key)?,
                None => run.plan.clone(),
            };
            let mut successor = create(plan, actor)?;
            successor.parent_run_id = Some(run.id);
            return Ok(Some(successor));
        }
        CommandKind::Stop if ready && matches!(state, State::Running | State::Queued) => {
            if let Some(i) = index {
                run.jobs[i].held = true;
                pause(&mut run.jobs[i]);
            } else {
                run.status = State::Stopping;
                run.jobs.iter_mut().for_each(pause);
            }
        }
        CommandKind::Start | CommandKind::Resume
            if state == State::Stopped
                && (index.is_some() || request.command == CommandKind::Resume) =>
        {
            if let Some(i) = index {
                if !ready {
                    return Err("Resume the run before starting this job".into());
                }
                let job = &mut run.jobs[i];
                job.held = false;
                transition(job, State::Queued, "");
            } else {
                run.status = if run.started_at.is_some() {
                    State::Running
                } else {
                    State::Queued
                };
                for job in &mut run.jobs {
                    if job.status == State::Stopped && !job.held {
                        transition(job, State::Queued, "");
                    }
                }
            }
        }
        CommandKind::Abort if !state.terminal() && state != State::Aborting => {
            if let Some(i) = index {
                abort(&mut run.jobs[i]);
            } else {
                run.status = State::Aborting;
                run.jobs.iter_mut().for_each(abort);
            }
        }
        _ => return Err(format!("Cannot {} work in state {state}", request.command)),
    }
    settle(run);
    Ok(None)
}

fn pause(job: &mut Job) {
    match job.status {
        State::Running => transition(
            job,
            State::Stopping,
            "Stop requested at the next step boundary",
        ),
        State::Queued => transition(job, State::Stopped, "Stopped before dispatch"),
        _ => (),
    }
}

fn abort(job: &mut Job) {
    if !job.status.terminal() {
        let status = if active(job.status) {
            State::Aborting
        } else {
            State::Aborted
        };
        transition(job, status, "Aborted by operator");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::execution::{Work, admit, example, record};
    use airstrike_model::{Observation, ObservationState};

    fn command(run: &mut Run, command: CommandKind) {
        let request = Control {
            revision: run.revision,
            command,
            ..Default::default()
        };
        control(run, &request, "operator").unwrap();
    }

    fn complete(run: &mut Run, work: &Work, state: ObservationState) {
        record(
            run,
            work,
            Observation {
                step: work.step.key.clone(),
                state,
                exit_code: Some(0),
                ..Default::default()
            },
        )
        .unwrap();
    }

    #[test]
    fn resume_starts_at_the_next_step_and_last_receipt_wins_a_stop_race() {
        let mut run = example(&["a", "b"], 1, 1);
        let one = admit(&mut run, &[]).unwrap().unwrap();
        command(&mut run, CommandKind::Stop);
        assert_eq!(run.status, State::Stopping);
        complete(&mut run, &one, ObservationState::Completed);
        assert_eq!(run.status, State::Stopped);
        assert!(admit(&mut run, &[]).unwrap().is_none());
        command(&mut run, CommandKind::Resume);
        let two = admit(&mut run, &[]).unwrap().unwrap();
        assert_eq!(two.attempt_id, one.attempt_id);
        assert_eq!(two.step.key, "b");
        command(&mut run, CommandKind::Stop);
        complete(&mut run, &two, ObservationState::Completed);
        assert_eq!(run.status, State::Finished);
        assert_eq!(run.jobs[0].trials[0].attempts[0].observations.len(), 2);
    }

    #[test]
    fn stopping_between_trials_preserves_the_completed_attempt() {
        let mut run = example(&["a"], 1, 2);
        let one = admit(&mut run, &[]).unwrap().unwrap();
        command(&mut run, CommandKind::Stop);
        complete(&mut run, &one, ObservationState::Completed);
        let saved = run.jobs[0].trials[0].clone();
        assert_eq!(saved.attempts[0].status, State::Finished);
        command(&mut run, CommandKind::Resume);
        let two = admit(&mut run, &[]).unwrap().unwrap();
        assert_ne!(two.trial_id, one.trial_id);
        assert_eq!(run.jobs[0].trials[0], saved);
    }

    #[test]
    fn abort_with_unknown_effects_holds_the_host_and_never_dispatches_more_work() {
        let mut run = example(&["a", "b"], 2, 1);
        let one = admit(&mut run, &[]).unwrap().unwrap();
        command(&mut run, CommandKind::Abort);
        assert_eq!(run.status, State::Aborting);
        assert_eq!(run.jobs[1].status, State::Aborted);
        complete(&mut run, &one, ObservationState::Uncertain);
        assert_eq!(run.status, State::Aborted);
        assert!(run.jobs[0].quarantined);
        assert!(admit(&mut run, &[]).unwrap().is_none());
    }

    #[test]
    fn run_pause_and_resume_preserve_individual_holds() {
        let mut run = example(&["check"], 2, 1);
        let mut request = Control {
            revision: 1,
            job_id: Some(run.jobs[0].id),
            command: CommandKind::Stop,
        };
        control(&mut run, &request, "operator").unwrap();
        request.job_id = None;
        control(&mut run, &request, "operator").unwrap();
        assert_eq!(run.status, State::Stopped);
        request.command = CommandKind::Start;
        assert!(control(&mut run, &request, "operator").is_err());
        request.command = CommandKind::Resume;
        request.job_id = Some(run.jobs[0].id);
        assert!(control(&mut run, &request, "operator").is_err());
        request.job_id = None;
        control(&mut run, &request, "operator").unwrap();
        assert_eq!(run.jobs[0].status, State::Stopped);
        assert_eq!(run.jobs[1].status, State::Queued);
        request.command = CommandKind::Start;
        request.job_id = Some(run.jobs[0].id);
        control(&mut run, &request, "operator").unwrap();
        assert_eq!(run.jobs[0].status, State::Queued);
        assert!(!run.jobs[0].held);
    }

    #[test]
    fn terminal_retry_links_fresh_jobs_without_reopening_aborted_work() {
        let mut run = example(&["check"], 2, 1);
        let mut request = Control {
            revision: 1,
            job_id: None,
            command: CommandKind::Abort,
        };
        control(&mut run, &request, "operator").unwrap();
        assert_eq!(run.status, State::Aborted);
        let previous = run.clone();
        request.command = CommandKind::Resume;
        assert!(control(&mut run, &request, "operator").is_err());
        request.job_id = Some(run.jobs[1].id);
        request.command = CommandKind::Retry;
        request.revision = 0;
        assert!(control(&mut run, &request, "operator").is_err());
        request.revision = 1;
        let linked = control(&mut run, &request, "operator").unwrap().unwrap();
        assert_eq!(run, previous);
        assert_eq!(linked.parent_run_id, Some(run.id));
        assert_eq!(linked.jobs.len(), 1);
        assert_eq!(linked.jobs[0].assignment_key, run.jobs[1].assignment_key);
        assert_ne!(linked.jobs[0].id, run.jobs[1].id);
        assert_eq!(linked.actor, "operator");
    }
}
