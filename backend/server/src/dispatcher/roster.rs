//! Only the lease holder admits work. Keep all of the Target's reservations
//! together, including stopped attempts and unresolved terminal quarantines.

use super::{Runtime, budget::MAX_INLINE, ledger::Ledger};
use airstrike_core::execution::{self, Work};
use airstrike_model::{Observation, Plan, Run, State};
use airstrike_storage::{Error, Result, Scope};
use std::{
    collections::{BTreeMap, HashMap},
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

    /// Visit each eligible Run once in storage order. A partial admission
    /// already considered its other jobs against the new reservations.
    pub fn candidates(&self) -> Vec<usize> {
        self.runs
            .iter()
            .enumerate()
            .filter_map(|(index, run)| {
                (matches!(run.status, State::Queued | State::Running)
                    && run
                        .jobs
                        .iter()
                        .any(|j| j.status == State::Queued && !j.held))
                .then_some(index)
            })
            .collect()
    }

    pub async fn admit_batch(
        &mut self,
        scope: &Scope,
        index: usize,
        limit: usize,
    ) -> Result<Option<(Vec<Work>, Arc<Plan>)>> {
        let mut next = Vec::new();
        let updated = scope
            .update_run(self.runs[index].id, None, |current| {
                next = execution::admit_many(current, &self.runs, limit).map_err(Error::Invalid)?;
                Ok(None)
            })
            .await?;
        // No intent escapes before its transaction has committed under lease.
        let prior = std::mem::replace(&mut self.runs[index], updated);
        Ok((!next.is_empty()).then(|| (next, self.share_plan(prior.id, prior.plan))))
    }

    #[cfg(test)]
    pub async fn admit(&mut self, scope: &Scope) -> Result<Option<(Work, Arc<Plan>)>> {
        for index in self.candidates() {
            if let Some((mut work, plan)) = self.admit_batch(scope, index, 1).await? {
                return Ok(work.pop().map(|item| (item, plan)));
            }
        }
        Ok(None)
    }

    /// A worker set can finish jobs from several Runs at once. Each Run has
    /// its own locked revision, spill allowance and assessment.
    pub async fn record_ready(
        &mut self,
        runtime: &Runtime,
        scope: &Scope,
        receipts: Vec<(&Work, Observation)>,
    ) -> Result<()> {
        let mut groups = BTreeMap::<_, Vec<_>>::new();
        for (work, obs) in receipts {
            groups.entry(work.run_id).or_default().push((work, obs));
        }
        for (id, batch) in groups {
            let current = self
                .runs
                .iter_mut()
                .find(|r| r.id == id)
                .ok_or(Error::NotFound)?;
            *current = self
                .ledger
                .record_many(runtime, scope, current, batch, MAX_INLINE)
                .await?;
        }
        Ok(())
    }

    #[cfg(test)]
    pub async fn record(
        &mut self,
        runtime: &Runtime,
        scope: &Scope,
        work: &Work,
        obs: Observation,
    ) -> Result<()> {
        self.record_ready(runtime, scope, vec![(work, obs)]).await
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
