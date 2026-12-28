//! Only the lease holder admits work. Keep all of the Target's reservations
//! together, including stopped attempts and unresolved terminal quarantines.

use super::{Runtime, ledger::Ledger};
use airstrike_core::execution::{self, Work};
use airstrike_model::{Observation, Plan, Run, State};
use airstrike_storage::{Error, Result, Scope};
use std::{
    collections::HashMap,
    sync::{Arc, Weak},
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

#[derive(Default)]
pub(super) struct Roster {
    runs: Vec<Run>,
    ledger: Ledger,
    plans: HashMap<Uuid, Weak<Plan>>,
}

impl Roster {
    pub async fn restore(scope: &Scope, runtime: &Runtime) -> Result<Self> {
        let mut roster = Self::default();
        for summary in scope.work().await? {
            let run = scope.active_run(summary.id).await?;
            roster
                .runs
                .push(roster.ledger.recover(runtime, scope, run).await?);
        }
        Ok(roster)
    }

    /// Observe controls submitted to any server without refetching every
    /// frozen plan on each poll. An owner release changes the projection
    /// without changing the historical run revision.
    pub async fn refresh(
        &mut self,
        scope: &Scope,
        active: &HashMap<Uuid, CancellationToken>,
    ) -> Result<bool> {
        let mut prior: HashMap<_, _> = self.runs.drain(..).map(|r| (r.id, r)).collect();
        let mut changed = false;
        for (summary, pending) in scope.scheduler_snapshot().await? {
            let run = match prior.remove(&summary.id) {
                Some(run)
                    if run.revision == summary.revision
                        && run
                            .jobs
                            .iter()
                            .all(|j| j.quarantined == pending.contains(&j.id)) =>
                {
                    run
                }
                _ => {
                    changed = true;
                    scope.active_run(summary.id).await?
                }
            };
            for job in &run.jobs {
                if job.status == State::Aborting
                    && let Some(cancel) = active.get(&job.id)
                {
                    cancel.cancel();
                }
            }
            self.runs.push(run);
        }
        Ok(changed || !prior.is_empty())
    }

    /// Plans are immutable for the lifetime of a Run. Share the same snapshot
    /// across concurrent steps, releasing it as soon as the last one finishes.
    fn share_plan(&mut self, run_id: Uuid, plan: Plan) -> Arc<Plan> {
        self.plans.retain(|_, plan| plan.strong_count() > 0);
        let slot = self.plans.entry(run_id).or_default();
        if let Some(shared) = slot.upgrade() {
            return shared;
        }
        let shared = Arc::new(plan);
        *slot = Arc::downgrade(&shared);
        shared
    }

    pub async fn admit(&mut self, scope: &Scope) -> Result<Option<(Work, Arc<Plan>)>> {
        for index in 0..self.runs.len() {
            let run = &self.runs[index];
            if !matches!(run.status, State::Queued | State::Running)
                || !run
                    .jobs
                    .iter()
                    .any(|j| j.status == State::Queued && !j.held)
            {
                continue;
            }
            let mut next = None;
            let updated = scope
                .update_run(run.id, None, |current| {
                    next = execution::admit(current, &self.runs).map_err(Error::Invalid)?;
                    Ok(None)
                })
                .await?;
            // Only an acknowledged commit permits exposing the work item.
            let prior = std::mem::replace(&mut self.runs[index], updated);
            if let Some(work) = next {
                return Ok(Some((work, self.share_plan(prior.id, prior.plan))));
            }
        }
        Ok(None)
    }

    pub async fn record(
        &mut self,
        runtime: &Runtime,
        scope: &Scope,
        work: &Work,
        obs: Observation,
    ) -> Result<()> {
        let current = self
            .runs
            .iter_mut()
            .find(|r| r.id == work.run_id)
            .ok_or(Error::NotFound)?;
        *current = self
            .ledger
            .record(runtime, scope, current, work, obs)
            .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concurrent_steps_share_a_plan_only_within_the_same_run() {
        let mut roster = Roster::default();
        let id = Uuid::now_v7();
        let first = roster.share_plan(id, Plan::default());
        let concurrent = roster.share_plan(id, Plan::default());
        assert!(Arc::ptr_eq(&first, &concurrent));
        let other = roster.share_plan(Uuid::now_v7(), Plan::default());
        assert!(!Arc::ptr_eq(&first, &other));
        drop((first, concurrent));
        assert!(roster.plans[&id].upgrade().is_none());
    }
}
