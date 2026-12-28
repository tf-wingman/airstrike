//! Serialize receipt commits under one lease. A successor reconciles every
//! outstanding intent before admitting any fresh operation.

use super::{
    Runtime,
    alerts::Alerts,
    budget::{Budget, EXHAUSTED, MAX_INLINE},
    logs, receipt,
};
use airstrike_core::execution::{self, Work};
use airstrike_model::{Observation, Run};
use airstrike_storage::{Error, Result, Scope};

#[derive(Default)]
pub(super) struct Ledger {
    budget: Budget,
    alerts: Alerts,
}

impl Ledger {
    pub async fn recover(&mut self, runtime: &Runtime, scope: &Scope, mut run: Run) -> Result<Run> {
        let pending = execution::pending(&run).map_err(Error::Invalid)?;
        let mut verified = Vec::new();
        for work in &pending {
            if let Some(obs) = runtime.reconcile(scope, &run.plan, work).await? {
                verified.push((work, obs));
            }
        }
        let uncertain = verified.len() < pending.len();
        if !verified.is_empty() {
            run = self
                .record_many(runtime, scope, &run, verified, MAX_INLINE)
                .await?;
        }
        if uncertain {
            run = scope
                .update_run(run.id, None, |run| {
                    execution::recover(run).map_err(Error::Invalid)?;
                    Ok(None)
                })
                .await?;
        }
        self.alerts
            .sync(scope, &run, runtime.incidents.as_ref())
            .await?;
        Ok(run)
    }

    pub async fn record_many(
        &mut self,
        runtime: &Runtime,
        scope: &Scope,
        snapshot: &Run,
        mut receipts: Vec<(&Work, Observation)>,
        inline_limit: usize,
    ) -> Result<Run> {
        let mut allowance = self.budget.allowance(snapshot, inline_limit);
        let mut cutoff = false;
        let mut states = Vec::with_capacity(receipts.len());
        for (work, obs) in &mut receipts {
            if let Some(file) = allowance.spill(obs) {
                cutoff = true;
                receipt::attach(&runtime.artifacts, scope, work, obs, file).await;
                allowance.include_replacement(obs);
            }
            states.push((*work, obs.state));
        }
        let run = scope
            .update_run(snapshot.id, None, |run| {
                execution::record_many(run, receipts).map_err(Error::Invalid)?;
                if cutoff {
                    execution::block_remaining(run, EXHAUSTED).map_err(Error::Invalid)?;
                }
                Ok(None)
            })
            .await?;
        self.alerts
            .sync(scope, &run, runtime.incidents.as_ref())
            .await?;
        logs::recorded(scope, &states).await?;
        Ok(run)
    }
}
