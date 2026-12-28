use airstrike_model::{Artifact, Job, Labels, Plan, Run, State, Step, Task, TestCase};
use std::borrow::Cow;
use uuid::Uuid;

/// One durable invocation intent. The dispatcher commits admission before effects.
/// Reconciliation uses this same identity and the frozen step definition.
#[derive(Clone, PartialEq)]
pub struct Work {
    pub run_id: Uuid,
    pub job_id: Uuid,
    pub trial_id: Uuid,
    pub attempt_id: Uuid,
    pub assignment_key: String,
    pub host: String,
    pub binding: String,
    pub step: Step,
    /// Only requested, verified stdout from prior steps in this attempt.
    pub outputs: Labels,
    /// References to published setup files available to enrolled commands.
    pub attachments: Vec<Artifact>,
}

impl std::fmt::Debug for Work {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Work")
            .field("run_id", &self.run_id)
            .field("job_id", &self.job_id)
            .field("trial_id", &self.trial_id)
            .field("attempt_id", &self.attempt_id)
            .field("step", &self.step.key)
            .finish_non_exhaustive()
    }
}

pub(super) const BUILD: &str = "_build";
pub(super) const FIXTURE: &str = "_fixture";

// Setup belongs to the Executor. These keys cannot be user-provided step keys.
pub(super) fn setup(case: &TestCase) -> impl Iterator<Item = (&'static str, &str, &'static str)> {
    [
        (BUILD, case.build.as_str(), "build.bin"),
        (FIXTURE, case.fixture.as_str(), "fixture.bin"),
    ]
    .into_iter()
    .filter(|(_, command, _)| !command.is_empty())
}

pub(super) fn step_at<'a>(
    case: &'a TestCase,
    selected: &[usize],
    mut index: usize,
) -> Option<Cow<'a, Step>> {
    for (key, command, _) in setup(case) {
        if index == 0 {
            return Some(Cow::Owned(Step {
                key: key.into(),
                task: Task::Command {
                    command: command.into(),
                },
                ..Step::default()
            }));
        }
        index -= 1;
    }
    case.steps.get(*selected.get(index)?).map(Cow::Borrowed)
}

pub(super) fn active(state: State) -> bool {
    matches!(state, State::Running | State::Stopping | State::Aborting)
}

/// Derive previously admitted work to look up worker receipts after lease loss.
/// The dispatcher must never interpret this result as permission to launch.
pub fn pending(run: &Run) -> Result<Vec<Work>, String> {
    run.jobs
        .iter()
        .filter(|job| active(job.status))
        .map(|job| intent(&run.plan, run.id, job))
        .collect()
}

pub(super) fn intent(plan: &Plan, run_id: Uuid, job: &Job) -> Result<Work, String> {
    let mut active_attempts = job.trials.iter().filter_map(|trial| {
        let attempt = trial.attempts.last()?;
        active(attempt.status).then_some((trial, attempt))
    });
    let (trial, attempt) = active_attempts.next().ok_or("Missing active attempt")?;
    if active_attempts.next().is_some() {
        return Err("Multiple active attempts for the same job".into());
    }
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
    let selected = crate::planner::active_steps(assignment, case);
    let step = step_at(case, &selected, attempt.observations.len()).ok_or("No pending step")?;
    // Normal advancement blocks consumers without usable inputs. If a restored
    // intent is malformed, the dispatcher rejects incomplete bindings before use.
    let outputs = super::inputs::capture(plan, assignment, case, &selected, attempt, &step)
        .unwrap_or_default();
    let host = if step.key == BUILD {
        &job.build_host
    } else {
        &job.host
    };
    let binding = plan
        .definition
        .hosts
        .iter()
        .find(|h| h.key == *host)
        .map(|h| &h.binding)
        .filter(|b| !b.is_empty())
        .ok_or("Missing worker binding")?;
    Ok(Work {
        run_id,
        job_id: job.id,
        trial_id: trial.id,
        attempt_id: attempt.id,
        assignment_key: assignment.key.clone(),
        host: host.clone(),
        binding: binding.clone(),
        attachments: super::handoff::available(case, attempt, &step),
        step: step.into_owned(),
        outputs,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_model::{Assignment, Attempt, Host, Observation, Trial};

    #[test]
    fn reconstructs_pending_setup_and_case_steps_without_reissuing_receipts() {
        let mut run = Run::default();
        run.plan.definition.hosts = ["builder", "tester"]
            .map(|key| Host {
                key: key.into(),
                binding: format!("{key}-binding"),
                ..Default::default()
            })
            .to_vec();
        run.plan.definition.cases.push(TestCase {
            build: "compile".into(),
            fixture: "prepare".into(),
            steps: vec![Step {
                key: "verify".into(),
                ..Default::default()
            }],
            ..Default::default()
        });
        run.plan.assignments.push(Assignment::default());
        let id = Uuid::now_v7();
        run.jobs.push(Job {
            host: "tester".into(),
            build_host: "builder".into(),
            status: State::Running,
            trials: vec![Trial {
                attempts: vec![Attempt {
                    id,
                    status: State::Running,
                    ..Default::default()
                }],
                ..Default::default()
            }],
            ..Default::default()
        });
        for (state, key, host) in [
            (State::Running, BUILD, "builder"),
            (State::Stopping, FIXTURE, "tester"),
            (State::Aborting, "verify", "tester"),
        ] {
            run.jobs[0].status = state;
            let mut work = pending(&run).unwrap().remove(0);
            assert!(work.outputs.is_empty());
            assert!(work.attachments.is_empty());
            work.outputs.insert("answer".into(), "private input".into());
            assert!(!format!("{work:?}").contains("private input"));
            assert_eq!(work.attempt_id, id);
            assert_eq!(work.step.key, key);
            assert_eq!(work.host, host);
            assert_eq!(work.binding, format!("{host}-binding"));
            run.jobs[0].trials[0].attempts[0]
                .observations
                .push(Observation {
                    step: key.into(),
                    ..Default::default()
                });
        }
        assert!(pending(&run).is_err());
        run.jobs[0].status = State::Stopped;
        assert!(pending(&run).unwrap().is_empty());
    }
}
