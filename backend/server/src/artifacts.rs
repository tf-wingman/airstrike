//! Persist immutable evidence outside the repository.

use airstrike_model::{Access, Artifact};
use airstrike_storage::{Error, Result as StorageResult, Scope};
use airstrike_workers::WorkerFile;
use tokio::task::spawn_blocking;
use uuid::Uuid;

#[cfg(unix)]
mod local;
#[cfg(unix)]
mod object;
#[cfg(unix)]
pub use local::ArtifactStore;
#[cfg(all(test, unix))]
mod tests;

impl ArtifactStore {
    /// Validate access before staging. Registration rechecks the current
    /// membership, scheduler lease and producer identity in PostgreSQL.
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
        let (key, artifact) = spawn_blocking(move || store.stage(target.id, run, file)).await??;
        // A lost commit acknowledgement is ambiguous. Leave bytes intact for
        // reconciliation to preserve any live reference.
        scope
            .record_artifact(run, Some(job), Some(attempt), &key, &artifact)
            .await?;
        Ok(artifact)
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

    fn stage(&self, _: Uuid, _: Uuid, _: WorkerFile) -> anyhow::Result<(String, Artifact)> {
        match *self {}
    }

    fn load(&self, _: Uuid, _: Uuid, _: Uuid, _: &str, _: &Artifact) -> anyhow::Result<Vec<u8>> {
        match *self {}
    }
}
