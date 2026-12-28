//! PostgreSQL owns the evidence references. The private object store verifies
//! bytes before publishing a reference and again when retrieving an object.

use crate::{Error, Result, Scope};
use airstrike_model::{Access, Artifact};
use serde_json::json;
use sqlx::types::Json;
use uuid::Uuid;

impl Scope {
    pub async fn record_artifact(
        &self,
        run_id: Uuid,
        job_id: Option<Uuid>,
        attempt_id: Option<Uuid>,
        storage_key: &str,
        artifact: &Artifact,
    ) -> Result<()> {
        self.publish_artifact(run_id, job_id, attempt_id, None, storage_key, artifact)
            .await
    }

    /// Deduplicate worker delivery across restarts using a stable step/file
    /// identity. An attempt may emit several distinct files.
    pub async fn record_step_artifact(
        &self,
        run_id: Uuid,
        job_id: Uuid,
        attempt_id: Uuid,
        producer_key: &str,
        storage_key: &str,
        artifact: &Artifact,
    ) -> Result<()> {
        self.publish_artifact(
            run_id,
            Some(job_id),
            Some(attempt_id),
            Some(producer_key),
            storage_key,
            artifact,
        )
        .await
    }

    pub async fn step_artifact(
        &self,
        run_id: Uuid,
        job_id: Uuid,
        attempt_id: Uuid,
        producer_key: &str,
    ) -> Result<Option<(String, Artifact)>> {
        let mut tx = self.write().await?;
        let row = sqlx::query_as::<_, (String, Json<Artifact>)>(
            "SELECT storage_key, data FROM evidence.object_version
             WHERE target_id=$1 AND run_id=$2 AND job_id=$3 AND attempt_id=$4 AND producer_key=$5",
        )
        .bind(self.target)
        .bind(run_id)
        .bind(job_id)
        .bind(attempt_id)
        .bind(producer_key)
        .fetch_optional(&mut *tx)
        .await?;
        self.finish(tx, None, row.map(|(key, Json(file))| (key, file)))
            .await
    }

    async fn publish_artifact(
        &self,
        run_id: Uuid,
        job_id: Option<Uuid>,
        attempt_id: Option<Uuid>,
        producer_key: Option<&str>,
        storage_key: &str,
        artifact: &Artifact,
    ) -> Result<()> {
        if artifact.id.is_nil()
            || producer_key.is_some_and(|key| key.trim().is_empty())
            || artifact.digest.len() != 64
            || !artifact.digest.bytes().all(|c| c.is_ascii_hexdigit())
            || storage_key.trim().is_empty()
            || artifact.media_type.is_empty()
            || (attempt_id.is_some() && job_id.is_none())
        {
            return Err(Error::Invalid("Invalid evidence metadata".into()));
        }
        let size = i64::try_from(artifact.bytes)
            .map_err(|_| Error::Invalid("Evidence size exceeds storage range".into()))?;
        let mut tx = self.write().await?;
        let inserted = sqlx::query(
            "INSERT INTO evidence.object_version
                (id, target_id, run_id, job_id, attempt_id, storage_key, digest, size_bytes, content_type, data, producer_key)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11) ON CONFLICT DO NOTHING",
        )
        .bind(artifact.id)
        .bind(self.target)
        .bind(run_id)
        .bind(job_id)
        .bind(attempt_id)
        .bind(storage_key)
        .bind(&artifact.digest)
        .bind(size)
        .bind(&artifact.media_type)
        .bind(Json(artifact))
        .bind(producer_key)
        .execute(&mut *tx)
        .await?;
        if inserted.rows_affected() == 1 {
            self.event(
                &mut tx,
                "artifact.recorded",
                Some(run_id),
                json!({"id":artifact.id, "job_id":job_id, "attempt_id":attempt_id}),
            )
            .await?;
        } else {
            // A repeated upload acknowledgment is safe only for exactly the
            // same producer, object version and immutable metadata.
            let same: bool = sqlx::query_scalar(
                "SELECT EXISTS (
                    SELECT FROM evidence.object_version
                    WHERE id=$1 AND target_id=$2 AND run_id=$3
                      AND job_id IS NOT DISTINCT FROM $4 AND attempt_id IS NOT DISTINCT FROM $5
                      AND storage_key=$6 AND data=$7 AND producer_key IS NOT DISTINCT FROM $8
                )",
            )
            .bind(artifact.id)
            .bind(self.target)
            .bind(run_id)
            .bind(job_id)
            .bind(attempt_id)
            .bind(storage_key)
            .bind(Json(artifact))
            .bind(producer_key)
            .fetch_one(&mut *tx)
            .await?;
            if !same {
                return Err(Error::Conflict(
                    "Evidence identity is already in use".into(),
                ));
            }
        }
        self.finish(tx, None, ()).await
    }

    /// Returns an internal object key for use by the trusted object store.
    pub async fn artifact(&self, run_id: Uuid, id: Uuid) -> Result<(String, Artifact)> {
        let mut tx = self.read().await?;
        let (key, Json(artifact)) = sqlx::query_as(
            "SELECT storage_key, data FROM evidence.object_version
             WHERE target_id=$1 AND run_id=$2 AND id=$3",
        )
        .bind(self.target)
        .bind(run_id)
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok((key, artifact))
    }

    /// Enumerate every registered object for a Run during an offline audit.
    /// Interrupted steps may have committed objects outside the final receipt.
    pub async fn artifact_ids(&self, run_id: Uuid, after: Option<Uuid>) -> Result<Vec<Uuid>> {
        let (mut tx, _) = self.read_as(Access::Owner).await?;
        let ids = sqlx::query_scalar(
            "SELECT id FROM evidence.object_version
             WHERE target_id=$1 AND run_id=$2 AND ($3::uuid IS NULL OR id>$3)
             ORDER BY id LIMIT 256",
        )
        .bind(self.target)
        .bind(run_id)
        .bind(after)
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(ids)
    }

    /// Owner-only reconciliation waits for pending reference writes and can
    /// inspect archived Targets. A negative result is not a deletion grant.
    pub async fn artifact_recorded(&self, run_id: Uuid, id: Uuid) -> Result<bool> {
        let (mut tx, _) = self.write_as(Access::Owner, true).await?;
        let recorded = sqlx::query_scalar(
            "SELECT EXISTS (SELECT FROM evidence.object_version
             WHERE target_id=$1 AND run_id=$2 AND id=$3)",
        )
        .bind(self.target)
        .bind(run_id)
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(recorded)
    }
}
