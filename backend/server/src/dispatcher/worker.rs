//! Invocation and reconciliation deliberately have different entry points.
//! Recovery only asks for existing evidence, never for a fresh response.

use super::{handoff, logs, receipt, request::Request};
use crate::artifacts::ArtifactStore;
use airstrike_model::{Observation, Task};
use airstrike_storage::{Error, Result, Scope};
use airstrike_workers::{Outcome, OutcomeState, WorkerFile};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

impl Request<'_> {
    pub(super) async fn lookup(&self, inputs: Vec<WorkerFile>) -> Option<Outcome> {
        if matches!(self.step.task, Task::Agent { .. }) {
            return None;
        }
        self.worker
            .receipt(&self.invocation(inputs))
            .await
            .ok()
            .flatten()
    }

    pub(super) async fn verified_receipt(
        &self,
        scope: &Scope,
        artifacts: &ArtifactStore,
    ) -> Result<Option<Outcome>> {
        match scope.check_bindings(&self.plan.definition).await {
            Err(Error::Invalid(_) | Error::Conflict(_)) => return Ok(None),
            result => result?,
        }
        logs::status(scope, self.work, "Checking the original worker receipt").await?;
        let Ok(inputs) = self.inputs(scope, artifacts).await else {
            return Ok(None);
        };
        Ok(self.lookup(inputs).await)
    }

    /// A lost SSH response may still have a committed result on the Host.
    /// Ask for it once while this lease is live. Any ambiguity preserves
    /// the original uncertainty and the corresponding quarantine.
    pub(super) async fn reconcile_reply(
        &self,
        scope: &Scope,
        artifacts: &ArtifactStore,
        reply: Outcome,
    ) -> Outcome {
        if reply.state == OutcomeState::Uncertain
            && let Ok(Some(mut saved)) = self.verified_receipt(scope, artifacts).await
            && saved.state != OutcomeState::Uncertain
        {
            saved.note_log_gap();
            return saved;
        }
        reply
    }

    pub(super) async fn invoke_worker(
        &self,
        scope: &Scope,
        artifacts: &ArtifactStore,
        inputs: Vec<WorkerFile>,
        cancel: CancellationToken,
    ) -> Observation {
        let (tx, rx) = mpsc::channel(64);
        let (outcome, forwarded) = tokio::join!(
            self.worker
                .invoke(self.invocation(inputs), cancel, Some(tx)),
            logs::forward(scope, self.work, rx),
        );
        let outcome = self.reconcile_reply(scope, artifacts, outcome).await;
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
        let checked = handoff::validate(self.worker.profile(), &self.step, &outcome);
        let (mut observation, files) = receipt::unpack(&self.step.key, outcome);
        if let Err(reason) = checked {
            receipt::evidence_error(&mut observation, reason);
            return observation;
        }
        for file in files {
            receipt::attach(artifacts, scope, self.work, &mut observation, file).await;
        }
        observation
    }
}
