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
        if artifact.id.is_nil()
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
                (id, target_id, run_id, job_id, attempt_id, storage_key, digest, size_bytes, content_type, data)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10) ON CONFLICT DO NOTHING",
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
                      AND storage_key=$6 AND data=$7
                )",
            )
            .bind(artifact.id)
            .bind(self.target)
            .bind(run_id)
            .bind(job_id)
            .bind(attempt_id)
            .bind(storage_key)
            .bind(Json(artifact))
            .fetch_one(&mut *tx)
            .await?;
            if !same {
                return Err(Error::Conflict(
                    "Evidence identity is already in use".into(),
                ));
            }
        }
        tx.commit().await?;
        Ok(())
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
