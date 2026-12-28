use super::lifecycle::{settle, transition};
use super::placement::{Reservations, select};
use super::work::intent;
use super::{Placement, Work};
use crate::{evaluator, planner};
use airstrike_model::{Assignment, Attempt, Job, Run, State, TestCase};
use chrono::Utc;
use std::collections::HashMap;
use uuid::Uuid;

/// Admit at most one step under a Target lease. The caller must commit the
/// returned intent before invoking a worker and include it in future snapshots.
/// A scan without an admission can still finish blocked jobs.
pub fn admit(run: &mut Run, others: &[Run]) -> Result<Option<Work>, String> {
    Ok(admit_many(run, others, 1)?.pop())
}

/// Choose up to `limit` distinct jobs in frozen roster order under one lease.
/// Each new reservation becomes visible before evaluating the next job. Commit
/// the entire update before dispatch and discard the transaction on any error.
pub fn admit_many(run: &mut Run, others: &[Run], limit: usize) -> Result<Vec<Work>, String> {
    if limit == 0 || !matches!(run.status, State::Queued | State::Running) {
        return Ok(Vec::new());
    }

    let current = run.plan.compiler == planner::compiler();
    let mut roster = Index {
        reservations: Reservations::snapshot(run, None, others)?,
        cases: run
            .plan
            .definition
            .cases
            .iter()
            .map(|c| (c.key.as_str(), c))
            .collect(),
        assignments: run
            .plan
            .assignments
            .iter()
            .map(|a| (a.key.as_str(), a))
            .collect(),
        jobs: run
            .jobs
            .iter()
            .enumerate()
            .map(|(i, j)| (j.assignment_key.clone(), i))
            .collect(),
        verified: HashMap::new(),
    };
    let mut work = Vec::new();
    let mut changed = false;
    let mut cursor = 0;
    let mut first_waiter = None;
    while cursor < run.jobs.len() {
        let index = cursor;
        cursor += 1;
        let job = &run.jobs[index];
        if job.status != State::Queued || job.held {
            continue;
        }
        let already_reserved = roster.reservations.take_held(&run.plan, job)?;
        let decision = if current {
            roster.eligible(run, job)?
        } else {
            Placement::Blocked("The frozen Program versions are no longer available".into())
        };
        match decision {
            Placement::Blocked(reason) => {
                transition(&mut run.jobs[index], State::Blocked, &reason);
                changed = true;
                // A terminal continuation freed its claims. Give earlier
                // waiters the first chance to use them, even at roster end.
                if already_reserved && let Some(first) = first_waiter.take() {
                    cursor = first;
                }
            }
            Placement::Wait => {
                first_waiter.get_or_insert(index);
                if already_reserved {
                    roster.reservations.reserve(&run.plan, job)?;
                }
                let reason = "Waiting for prerequisites or capacity to become available";
                if job.reason != reason {
                    run.jobs[index].reason = reason.into();
                    changed = true;
                }
            }
            Placement::Ready { host, build_host } => {
                let now = Utc::now();
                let job = &mut run.jobs[index];
                job.host = host;
                job.build_host = build_host;
                job.started_at.get_or_insert(now);
                let trial = job
                    .trials
                    .iter_mut()
                    .find(|trial| {
                        trial
                            .attempts
                            .last()
                            .is_none_or(|attempt| attempt.status != State::Finished)
                    })
                    .ok_or("No remaining trial for this job")?;
                match trial.attempts.last().map(|a| a.status) {
                    Some(State::Queued) => (),
                    None | Some(State::Error) => {
                        if !trial.attempts.is_empty()
                            && !super::retry::authorized(&run.plan, &job.assignment_key, trial)
                        {
                            return Err("The frozen policy does not permit another attempt".into());
                        }
                        trial.attempts.push(Attempt {
                            id: Uuid::now_v7(),
                            ordinal: trial.attempts.len() as u32 + 1,
                            started_at: now,
                            ..Default::default()
                        });
                    }
                    _ => return Err("Attempt is not eligible for dispatch".into()),
                }
                transition(job, State::Running, "");
                run.status = State::Running;
                run.started_at.get_or_insert(now);
                work.push(intent(&run.plan, run.id, job)?);
                changed = true;
                if work.len() == limit {
                    break;
                }
                roster.reservations.reserve(&run.plan, job)?;
            }
        }
    }
    if changed {
        settle(run);
    }
    Ok(work)
}

// Build lookup tables once per admission scan, even if thousands of
// assignments are waiting for the same host or prerequisite.
struct Index<'a> {
    assignments: HashMap<&'a str, &'a Assignment>,
    cases: HashMap<&'a str, &'a TestCase>,
    jobs: HashMap<String, usize>,
    verified: HashMap<usize, bool>,
    reservations: Reservations,
}

impl Index<'_> {
    fn eligible(&mut self, run: &Run, job: &Job) -> Result<Placement, String> {
        let assignment = self
            .assignments
            .get(job.assignment_key.as_str())
            .ok_or("Missing accepted assignment")?;
        let case = self
            .cases
            .get(assignment.case.as_str())
            .ok_or("Missing accepted case")?;
        let mut waiting = false;
        for key in &assignment.requires {
            let index = *self.jobs.get(key).ok_or("Missing prerequisite job")?;
            let prior = &run.jobs[index];
            if !prior.status.terminal() {
                waiting = true;
            } else if !*self
                .verified
                .entry(index)
                .or_insert_with(|| evaluator::job_passed(run, prior))
            {
                return Ok(Placement::Blocked(format!(
                    "Prerequisite {} supplied no verified output",
                    prior.id
                )));
            }
        }
        if waiting {
            Ok(Placement::Wait)
        } else {
            Ok(select(
                &run.plan.definition,
                job,
                &self.reservations,
                assignment,
                case,
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::execution::{example, pending, recover};

    #[test]
    fn repeated_scans_skip_live_intents_and_foreign_claims_block_overcommit() {
        let mut first = example(&["one"], 2, 1);
        let work = admit(&mut first, &[]).unwrap().unwrap();
        assert_eq!(pending(&first).unwrap(), [work]);
        assert!(admit(&mut first, &[]).unwrap().is_none());
        assert_eq!(first.jobs[0].trials[0].attempts.len(), 1);
        assert_eq!(first.jobs[1].status, State::Queued);
        let mut second = example(&["two"], 1, 1);
        second.target_id = first.target_id;
        assert!(
            admit(&mut second, std::slice::from_ref(&first))
                .unwrap()
                .is_none()
        );
        assert_eq!(second.jobs[0].status, State::Queued);
        recover(&mut first).unwrap();
        assert!(admit(&mut second, &[first]).unwrap().is_none());
        assert_eq!(second.status, State::Blocked);
        assert!(second.jobs[0].reason.contains("quarantined"));
    }

    #[test]
    fn failed_dependencies_do_not_stop_independent_work() {
        let mut run = example(&["check"], 3, 1);
        run.plan.assignments[0].blocked = "Missing toolchain".into();
        run.plan.assignments[1].requires.push("job0".into());
        let independent = admit(&mut run, &[]).unwrap().unwrap();
        assert_eq!(independent.job_id, run.jobs[2].id);
        assert_eq!(run.jobs[0].status, State::Blocked);
        assert_eq!(run.jobs[1].status, State::Blocked);
        assert!(run.jobs[1].reason.contains("Prerequisite"));
    }

    #[test]
    fn compiler_drift_closes_dispatch() {
        let mut run = example(&["check"], 1, 1);
        run.plan.compiler.clear();
        assert!(admit(&mut run, &[]).unwrap().is_none());
        assert_eq!(run.status, State::Blocked);
        assert!(run.started_at.is_none());
        assert!(run.finished_at.is_some());
    }
}
