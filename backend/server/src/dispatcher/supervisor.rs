//! Each server has one local supervisor per active Target. PostgreSQL chooses
//! which supervisor can admit work and accept results across all servers.

use super::{Dispatcher, LEASE_SECONDS, Runtime, roster::Roster};
use airstrike_core::execution::Work;
use airstrike_model::{Access, Observation};
use airstrike_storage::{Error, Result, Scope};
use std::{collections::HashMap, time::Duration};
use tokio::{
    sync::watch,
    task::JoinSet,
    time::{Instant, sleep, sleep_until, timeout},
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

type Operations = JoinSet<(Work, Result<Observation>)>;

// Bound concurrent step supervision. Host and inventory capacity can further
// restrict admission. Queued steps remain in storage until a slot is free.
const MAX_ACTIVE: usize = 32;
const CONTROL_POLL: Duration = Duration::from_millis(250);

impl Dispatcher {
    /// Signal only after committing a launch or control, and once at startup.
    pub fn spawn(&self, scope: Scope) {
        let runtime = self.runtime.clone();
        self.wakeups
            .signal(scope.target_id(), scope, move |rx| runtime.serve(rx));
    }
}

async fn heartbeat(scope: &Scope) -> Error {
    let interval = Duration::from_secs(LEASE_SECONDS as u64 / 3);
    loop {
        sleep(interval).await;
        match timeout(interval, scope.renew_lease(LEASE_SECONDS)).await {
            Ok(Ok(())) => (),
            Ok(Err(error)) => return error,
            Err(_) => return Error::Conflict("Lease renewal timed out".into()),
        }
    }
}

impl Runtime {
    async fn serve(self, mut rx: watch::Receiver<Scope>) {
        let holder = Uuid::now_v7();
        while rx.has_changed().is_ok() {
            let scope = rx.borrow_and_update().clone();
            let result = match scope.acquire_lease(holder, LEASE_SECONDS).await {
                Ok(Some(lease)) => self.hold(&scope.with_lease(lease), &mut rx).await,
                Ok(None) => Ok(false),
                Err(error) => Err(error),
            };
            let idle = match result {
                Ok(idle) => idle,
                Err(Error::Forbidden | Error::NotFound) => true,
                Err(_) => {
                    tracing::warn!(target_id = %scope.target_id(), "Scheduler paused pending reconciliation");
                    scope
                        .authorize(Access::Operator)
                        .await
                        .is_ok_and(|t| t.archived)
                }
            };
            tokio::select! {
                _ = rx.changed() => (),
                _ = sleep(Duration::from_secs(1)), if !idle => (),
            }
        }
    }

    pub(super) async fn hold(
        &self,
        scope: &Scope,
        rx: &mut watch::Receiver<Scope>,
    ) -> Result<bool> {
        let cancelled = CancellationToken::new();
        let mut tasks = JoinSet::new();
        let result = tokio::select! {
            result = self.schedule(scope, rx, &cancelled, &mut tasks) => result,
            error = heartbeat(scope) => Err(error),
        };
        // Never drop worker futures on loss of authority. Allow their cleanup
        // to complete and the independent worker journals to retain receipts.
        cancelled.cancel();
        while tasks.join_next().await.is_some() {}
        let _ = scope.release_lease().await;
        // A membership change can wake the polling loop and revoke its
        // principal in the same commit. That wake has already been consumed.
        // Retry with the new principal immediately.
        if result.is_err() && rx.borrow().actor_id() != scope.actor_id() {
            return Ok(false);
        }
        result.map(|()| true)
    }

    async fn schedule(
        &self,
        scope: &Scope,
        rx: &mut watch::Receiver<Scope>,
        cancelled: &CancellationToken,
        tasks: &mut Operations,
    ) -> Result<()> {
        let mut jobs = Roster::restore(scope, self).await?;
        let mut active = HashMap::new();
        let mut scan = true;
        loop {
            // A batch of large Run updates can take longer than the control
            // interval. Check local wakes between admissions and yield to
            // persisted controls from other servers when the poll is due.
            let poll = Instant::now() + CONTROL_POLL;
            // More workers can finish during the previous receipt commit.
            // Account for their slots before scanning for new admissions.
            let ready = tasks.try_join_next();
            if scan && ready.is_none() {
                scan = false;
                for index in jobs.candidates() {
                    if tasks.len() >= MAX_ACTIVE
                        || !matches!(rx.has_changed(), Ok(false))
                        || (!tasks.is_empty() && Instant::now() >= poll)
                    {
                        scan = true;
                        break;
                    }
                    let slots = MAX_ACTIVE - tasks.len();
                    let Some((batch, plan)) = jobs.admit_batch(scope, index, slots).await? else {
                        continue;
                    };
                    for work in batch {
                        let token = cancelled.child_token();
                        active.insert(work.job_id, token.clone());
                        let runtime = self.clone();
                        let scope = scope.clone();
                        let plan = plan.clone();
                        tasks.spawn(async move {
                            let result = runtime.perform(&scope, &plan, &work, token).await;
                            (work, result)
                        });
                    }
                }
            }
            let completed = match ready {
                Some(done) => Some(done),
                None if tasks.is_empty() => return Ok(()),
                None => tokio::select! {
                    done = tasks.join_next() => done,
                    _ = rx.changed(), if rx.has_changed().is_ok() => None,
                    _ = sleep_until(poll) => None,
                },
            };
            if let Some(done) = completed {
                // Take only already-complete receipts. A slow job must not
                // hold up publication or delay controls on other jobs.
                let mut works = Vec::new();
                let mut observations = Vec::new();
                let more = std::iter::from_fn(|| tasks.try_join_next());
                for joined in std::iter::once(done).chain(more) {
                    let (work, result) = joined.map_err(|e| Error::Internal(e.into()))?;
                    active.remove(&work.job_id);
                    works.push(work);
                    observations.push(result?);
                }
                let receipts = works.iter().zip(observations).collect();
                jobs.record_ready(self, scope, receipts).await?;
                scan = true;
            }
            scan |= jobs.refresh(scope, &active).await?;
        }
    }
}
