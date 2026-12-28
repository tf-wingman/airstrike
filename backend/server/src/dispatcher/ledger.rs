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
        let mut uncertain = false;
        for work in pending {
            match runtime.reconcile(scope, &run.plan, &work).await? {
                Some(obs) => {
                    run = self.record(runtime, scope, &run, &work, obs).await?;
                }
                None => uncertain = true,
            }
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

    pub async fn record(
        &mut self,
        runtime: &Runtime,
        scope: &Scope,
        snapshot: &Run,
        work: &Work,
        mut obs: Observation,
    ) -> Result<Run> {
        let mut allowance = self.budget.allowance(snapshot, MAX_INLINE);
        let overflow = allowance.spill(&mut obs);
        let cutoff = overflow.is_some();
        if let Some(file) = overflow {
            receipt::attach(&runtime.artifacts, scope, work, &mut obs, file).await;
            allowance.include_replacement(&obs);
        }
        let state = obs.state;
        let run = scope
            .update_run(work.run_id, None, |run| {
                execution::record(run, work, obs).map_err(Error::Invalid)?;
                if cutoff {
                    execution::block_remaining(run, EXHAUSTED).map_err(Error::Invalid)?;
                }
                Ok(None)
            })
            .await?;
        self.alerts
            .sync(scope, &run, runtime.incidents.as_ref())
            .await?;
        logs::status(scope, work, format!("Recorded {state} receipt")).await?;
        Ok(run)
    }
}
