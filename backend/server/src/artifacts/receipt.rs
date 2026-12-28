//! Match redelivered attachments to the original step occurrence. The worker
//! and the dispatcher can both be restarted between upload and observation.

use super::{ArtifactStore, object::describe};
use airstrike_core::execution::Work;
use airstrike_model::{Artifact, digest};
use airstrike_storage::{Error, Scope};
use airstrike_workers::WorkerFile;
use anyhow::{Result, ensure};
use tokio::task::spawn_blocking;
use uuid::Uuid;

fn producer_key(step: &str, name: &str) -> String {
    digest(&(step, name))
}

impl ArtifactStore {
    /// Verify the source occurrence and its immutable bytes before handing
    /// an earlier step's output to a consumer in the very same attempt.
    pub async fn get_step(
        &self,
        scope: &Scope,
        work: &Work,
        source: &str,
        expected: &Artifact,
    ) -> Result<WorkerFile> {
        let key = producer_key(source, &expected.name);
        let source = scope
            .step_artifact(work.run_id, work.job_id, work.attempt_id, &key)
            .await?;
        ensure!(
            source.as_ref().is_some_and(|(_, file)| file == expected),
            "Attachment does not match its source step"
        );
        let (file, data) = self.get(scope, work.run_id, expected.id).await?;
        ensure!(&file == expected, "Attachment metadata changed");
        Ok(WorkerFile {
            name: file.name,
            media_type: file.media_type,
            data,
        })
    }

    /// Each attachment name identifies one output within a step. Independent
    /// steps and attempts may use the same name or return identical bytes.
    pub async fn put_step(&self, scope: &Scope, work: &Work, file: WorkerFile) -> Result<Artifact> {
        let target = scope.target_id();
        let (run, job, attempt) = (work.run_id, work.job_id, work.attempt_id);
        let producer = producer_key(&work.step.key, &file.name);
        let lookup = || scope.step_artifact(run, job, attempt, &producer);
        let store = self.clone();
        if let Some(receipt) = lookup().await? {
            return spawn_blocking(move || store.replay(target, run, receipt, describe(&file)?))
                .await?;
        }
        let (key, artifact, upload) =
            spawn_blocking(move || store.stage(target, run, file)).await??;
        let result = scope
            .record_step_artifact(run, job, attempt, &producer, &key, &artifact)
            .await;
        match result {
            Ok(()) => Ok(artifact),
            Err(error @ Error::Conflict(_)) => {
                // Another delivery may have won publication. Recheck the
                // lease and verify the committed object before acknowledging.
                let Some(receipt) = lookup().await? else {
                    return Err(error.into());
                };
                let store = self.clone();
                spawn_blocking(move || {
                    let staged = artifact.id;
                    let original = store.replay(target, run, receipt, artifact)?;
                    #[cfg(unix)]
                    if staged != original.id {
                        store.discard_duplicate(target, run, staged, &upload)?;
                    }
                    Ok(original)
                })
                .await?
            }
            Err(error) => Err(error.into()),
        }
    }

    fn replay(
        &self,
        target: Uuid,
        run: Uuid,
        (key, original): (String, Artifact),
        mut incoming: Artifact,
    ) -> Result<Artifact> {
        incoming.id = original.id;
        ensure!(incoming == original, "Attachment changed during redelivery");
        self.load(target, run, original.id, &key, &original)?;
        Ok(original)
    }
}
