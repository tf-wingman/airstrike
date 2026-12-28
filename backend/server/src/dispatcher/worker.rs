//! Invocation and reconciliation deliberately have different entry points.
//! Recovery only asks for existing evidence, never for a fresh response.

use super::{logs, receipt, request::Request};
use crate::artifacts::ArtifactStore;
use airstrike_model::{Observation, Task};
use airstrike_storage::Scope;
use airstrike_workers::Outcome;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

impl Request<'_> {
    pub(super) async fn lookup(&self) -> Option<Outcome> {
        if matches!(self.step.task, Task::Agent { .. }) {
            return None;
        }
        self.worker.receipt(&self.invocation()).await.ok().flatten()
    }

    pub(super) async fn invoke_worker(
        &self,
        scope: &Scope,
        artifacts: &ArtifactStore,
        cancel: CancellationToken,
    ) -> Observation {
        let (tx, rx) = mpsc::channel(64);
        let (outcome, forwarded) = tokio::join!(
            self.worker.invoke(self.invocation(), cancel, Some(tx)),
            logs::forward(scope, self.work, rx),
        );
        let mut obs = self.ingest(scope, artifacts, outcome).await;
        if forwarded.is_err() {
            receipt::evidence_error(&mut obs, "Live worker log could not be persisted");
        }
        obs
    }

    pub(super) async fn ingest(
        &self,
        scope: &Scope,
        artifacts: &ArtifactStore,
        outcome: Outcome,
    ) -> Observation {
        let (mut observation, files) = receipt::unpack(&self.step.key, outcome);
        for file in files {
            receipt::attach(artifacts, scope, self.work, &mut observation, file).await;
        }
        observation
    }
}
