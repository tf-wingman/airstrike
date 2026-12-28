//! Supervise workers and leases for the running assignments in a Target.

mod alerts;
mod bindings;
mod budget;
mod handoff;
mod ledger;
mod logs;
mod perform;
mod permissions;
mod receipt;
mod request;
mod roster;
mod supervisor;
#[cfg(all(test, unix))]
mod tests;
mod wakeups;
mod worker;

pub(crate) use bindings::check_host;
pub(crate) use permissions::allowed as agent_allowed;
pub(crate) const LEASE_SECONDS: i32 = 15;

use crate::{agents::Agents, artifacts::ArtifactStore, incidents::Incidents};
use airstrike_core::execution::Work;
use airstrike_model::{Observation, Plan};
use airstrike_storage::{Error, Result, Scope};
use airstrike_workers::Worker;
use request::Request;
use std::{collections::BTreeMap, sync::Arc};
use uuid::Uuid;
use wakeups::Wakeups;

#[derive(Clone)]
pub struct Dispatcher {
    wakeups: Arc<Wakeups<Scope>>,
    runtime: Runtime,
}

// Supervisors hold only the runtime. Dropping the last Dispatcher closes all
// wakeup channels and allows any active supervisors to drain.
#[derive(Clone)]
struct Runtime {
    workers: Arc<BTreeMap<String, Worker>>,
    grants: Arc<BTreeMap<String, Uuid>>,
    artifacts: ArtifactStore,
    agents: Agents,
    incidents: Option<Incidents>,
}

impl Dispatcher {
    pub fn new(
        workers: Arc<BTreeMap<String, Worker>>,
        artifacts: ArtifactStore,
        agents: Agents,
    ) -> Self {
        Self {
            wakeups: Arc::new(Wakeups::new()),
            runtime: Runtime {
                workers,
                grants: Arc::default(),
                artifacts,
                agents,
                incidents: None,
            },
        }
    }

    pub fn with_grants(mut self, grants: Arc<BTreeMap<String, Uuid>>) -> Self {
        self.runtime.grants = grants;
        self
    }

    pub fn with_incidents(mut self, incidents: Incidents) -> Self {
        self.runtime.incidents = Some(incidents);
        self
    }

    pub async fn shutdown(&self) {
        self.wakeups.shutdown().await;
    }
}

impl Runtime {
    /// Probe the original journal before quarantining a lost invocation.
    /// This path never launches a case, retries a turn or requests a grade.
    async fn reconcile(
        &self,
        scope: &Scope,
        plan: &Plan,
        work: &Work,
    ) -> Result<Option<Observation>> {
        if scope.target_id() != plan.target_id {
            return Err(Error::Forbidden);
        }
        let Ok(request) = Request::prepare(plan, work, &self.workers, &self.grants) else {
            return Ok(None);
        };
        let Some(outcome) = request.verified_receipt(scope, &self.artifacts).await? else {
            return Ok(None);
        };
        let mut obs = request.ingest(scope, &self.artifacts, outcome).await;
        receipt::process(&plan.definition, &request.step, &mut obs);
        Ok(Some(obs))
    }
}
