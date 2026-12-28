//! Human references form an append-only chain for each frozen Judge result.
//! They never change a Run or its assessment.

use crate::{Command, Error, Result, Scope, Tx};
use airstrike_model::{JudgeReference, ReferenceInput};
use serde_json::json;
use sqlx::types::Json;
use uuid::Uuid;

// Only static SQL fragments are shared across queries. Bind all supplied data.
const REFERENCE: &str = "jsonb_build_object(
    'id', r.id, 'target_id', r.target_id, 'run_id', r.run_id,
    'assessment_digest', r.assessment_digest, 'key', r.check_key,
    'trial_id', r.trial_id, 'attempt_id', r.attempt_id,
    'verdict', r.verdict, 'reason', r.reason, 'reviewer_id', r.reviewer_id,
    'previous_id', r.previous_id, 'created_at', r.created_at
)";

// Follow the links to determine which judgment is current. Timestamps can tie.
const HEAD: &str = "NOT EXISTS (
    SELECT FROM evidence.judge_reference next
    WHERE next.target_id = r.target_id AND next.run_id = r.run_id AND next.previous_id = r.id
)";

impl Scope {
    async fn reference_read(&self, run: Uuid) -> Result<Tx> {
        let mut tx = self.read().await?;
        sqlx::query("SELECT FROM execution.run WHERE target_id = $1 AND id = $2")
            .bind(self.target)
            .bind(run)
            .fetch_one(&mut *tx)
            .await?;
        Ok(tx)
    }

    /// Read only the current reference for each assessed trial.
    pub async fn judge_references(&self, run: Uuid) -> Result<Vec<JudgeReference>> {
        let mut tx = self.reference_read(run).await?;
        let rows = sqlx::query_scalar::<_, Json<JudgeReference>>(&format!(
            "SELECT {REFERENCE} FROM evidence.judge_reference r
             WHERE r.target_id = $1 AND r.run_id = $2 AND {HEAD}
             ORDER BY r.check_key COLLATE \"C\", r.trial_id, r.attempt_id, r.id"
        ))
        .bind(self.target)
        .bind(run)
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(rows.into_iter().map(|Json(row)| row).collect())
    }

    /// Return at most the latest 100 decisions for one check and trial.
    pub async fn judge_history(
        &self,
        run: Uuid,
        key: &str,
        trial_id: Uuid,
    ) -> Result<Vec<JudgeReference>> {
        let mut tx = self.reference_read(run).await?;
        let rows = sqlx::query_scalar::<_, Json<JudgeReference>>(&format!(
            "SELECT {REFERENCE} FROM evidence.judge_reference r
             WHERE r.target_id = $1 AND r.run_id = $2 AND r.check_key = $3 AND r.trial_id = $4
             ORDER BY r.created_at DESC, r.id DESC LIMIT 100"
        ))
        .bind(self.target)
        .bind(run)
        .bind(key)
        .bind(trial_id)
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(rows.into_iter().map(|Json(row)| row).collect())
    }

    /// Compare the requested predecessor under the Target lock. Replays of a
    /// previously accepted command keep their original response after correction.
    pub async fn record_judge_reference(
        &self,
        cmd: &Command,
        run: Uuid,
        input: &ReferenceInput,
    ) -> Result<JudgeReference> {
        let mut tx = self.write().await?;
        if let Some(response) = self.replay(&mut tx, Some(cmd)).await? {
            return Ok(response);
        }
        let current: Option<Uuid> = sqlx::query_scalar(&format!(
            "SELECT (
                SELECT r.id FROM evidence.judge_reference r
                WHERE r.target_id = $1 AND r.run_id = $2 AND r.assessment_digest = $3
                  AND r.check_key = $4 AND r.trial_id = $5 AND r.attempt_id = $6 AND {HEAD}
             ) FROM execution.run WHERE target_id = $1 AND id = $2"
        ))
        .bind(self.target)
        .bind(run)
        .bind(&input.assessment_digest)
        .bind(&input.key)
        .bind(input.trial_id)
        .bind(input.attempt_id)
        .fetch_one(&mut *tx)
        .await?;
        if current != input.previous_id {
            return Err(Error::Conflict(
                "The Judge reference changed. Refresh it before submitting.".into(),
            ));
        }
        let Json(reference) = sqlx::query_scalar::<_, Json<JudgeReference>>(&format!(
            "INSERT INTO evidence.judge_reference AS r
                (target_id, run_id, assessment_digest, check_key, trial_id, attempt_id,
                 verdict, reason, reviewer_id, previous_id)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
             RETURNING {REFERENCE}"
        ))
        .bind(self.target)
        .bind(run)
        .bind(&input.assessment_digest)
        .bind(&input.key)
        .bind(input.trial_id)
        .bind(input.attempt_id)
        .bind(input.verdict.to_string())
        .bind(&input.reason)
        .bind(self.actor)
        .bind(input.previous_id)
        .fetch_one(&mut *tx)
        .await?;
        self.event(
            &mut tx,
            "judge_reference.recorded",
            Some(run),
            json!({
                "id": reference.id, "trial_id": reference.trial_id,
                "attempt_id": reference.attempt_id, "previous_id": reference.previous_id
            }),
        )
        .await?;
        self.finish(tx, Some(cmd), reference).await
    }
}
