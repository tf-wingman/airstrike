//! Persist immutable evidence outside the repository.
//!
//! Give the Unix service a private absolute directory on a local filesystem
//! supporting directory sync and advisory file locks. Keep this tree outside
//! static assets and worker workspaces. Back it up alongside PostgreSQL and
//! preserve file ownership and modes when restoring.
//!
//! Workers send a leaf name, media type and up to 8 MiB per file. Route step
//! outputs through [`ArtifactStore::put_step`] to reconcile repeated delivery.
//! PostgreSQL publishes the reference only after the store verifies the bytes.
//! Downloads use [`ArtifactStore::get`] to recheck access, size and SHA-256.
//!
//! An interruption can leave a staged file without a committed reference.
//! Owners can inspect [`ArtifactStore::unregistered`] and compare the results
//! with the worker receipts. This inspection never changes retained files.

use airstrike_model::{Access, Artifact};
use airstrike_storage::{Error, Result as StorageResult, Scope};
use airstrike_workers::WorkerFile;
use tokio::task::spawn_blocking;
use uuid::Uuid;

#[cfg(unix)]
mod local;
mod object;
mod receipt;
#[cfg(unix)]
pub use local::ArtifactStore;
#[cfg(all(test, unix))]
mod tests;

impl ArtifactStore {
    /// Record an individual attachment outside a repeatable step. Each call
    /// creates a new object. Registration rechecks the current membership,
    /// scheduler lease and producer identity in PostgreSQL.
    pub async fn put(
        &self,
        scope: &Scope,
        run: Uuid,
        job: Uuid,
        attempt: Uuid,
        file: WorkerFile,
    ) -> anyhow::Result<Artifact> {
        let target = scope.authorize(Access::Operator).await?;
        anyhow::ensure!(!target.archived, "Target is archived");
        let store = self.clone();
        let (key, artifact, upload) =
            spawn_blocking(move || store.stage(target.id, run, file)).await??;
        // A lost commit acknowledgement is ambiguous. Leave bytes intact for
        // reconciliation to preserve any live reference.
        scope
            .record_artifact(run, Some(job), Some(attempt), &key, &artifact)
            .await?;
        drop(upload);
        Ok(artifact)
    }

    /// Report (run, object) IDs requiring owner investigation. Skip active
    /// uploads. A missing reference alone never authorizes deletion.
    pub async fn unregistered(&self, scope: &Scope) -> StorageResult<Vec<(Uuid, Uuid)>> {
        let target = scope.authorize(Access::Owner).await?;
        let store = self.clone();
        let candidates = spawn_blocking(move || store.candidates(target.id))
            .await
            .map_err(|error| Error::Internal(error.into()))??;
        let mut missing = Vec::new();
        for (run, id) in candidates {
            if !scope.artifact_recorded(run, id).await? {
                missing.push((run, id));
            }
        }
        missing.sort_unstable();
        Ok(missing)
    }

    /// Resolve permissions and the exact metadata before touching the store.
    pub async fn get(
        &self,
        scope: &Scope,
        run: Uuid,
        id: Uuid,
    ) -> StorageResult<(Artifact, Vec<u8>)> {
        let (key, artifact) = scope.artifact(run, id).await?;
        let target = scope.target_id();
        let store = self.clone();
        spawn_blocking(move || {
            let data = store.load(target, run, id, &key, &artifact).map_err(|_| {
                Error::Conflict("Artifact is unavailable or failed verification".into())
            })?;
            Ok((artifact, data))
        })
        .await
        .map_err(|error| Error::Internal(error.into()))?
    }
}

#[cfg(not(unix))]
#[derive(Clone)]
pub enum ArtifactStore {}

#[cfg(not(unix))]
impl ArtifactStore {
    pub fn new(_: std::path::PathBuf) -> anyhow::Result<Self> {
        anyhow::bail!("The local evidence store requires a Unix server")
    }

    fn stage(
        &self,
        _: Uuid,
        _: Uuid,
        _: WorkerFile,
    ) -> anyhow::Result<(String, Artifact, std::fs::File)> {
        match *self {}
    }

    fn candidates(&self, _: Uuid) -> anyhow::Result<Vec<(Uuid, Uuid)>> {
        match *self {}
    }

    fn load(&self, _: Uuid, _: Uuid, _: Uuid, _: &str, _: &Artifact) -> anyhow::Result<Vec<u8>> {
        match *self {}
    }
}
