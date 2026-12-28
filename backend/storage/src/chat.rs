//! Recent Target history for chat, excluding plans, attempts and raw evidence.

use crate::{Result, Scope};
use airstrike_model::{Revision, RunSummary};
use uuid::Uuid;

#[derive(Debug, sqlx::FromRow)]
pub struct ChatHistory {
    #[sqlx(json)]
    pub revisions: Vec<Revision>,
    pub revision_count: i64,
    #[sqlx(json)]
    pub runs: Vec<RunSummary>,
    pub run_count: i64,
    pub selected_run: Option<Uuid>,
}

impl Scope {
    /// Read counts and eight recent records of each kind in one snapshot.
    /// An explicit reference can select an older Run but must never fall back
    /// to a different Run when all supplied IDs are unknown to this Target.
    pub async fn chat_history(&self, requested_runs: &[Uuid]) -> Result<ChatHistory> {
        let mut tx = self.read().await?;
        // Revisions start at one and advance without gaps. Limit the revision
        // metadata before joining authors, and probe each requested UUID by
        // its unique key independently of the eight recent summaries.
        let mut history = sqlx::query_as::<_, ChatHistory>(
            "SELECT t.revision::bigint AS revision_count,
                (SELECT count(*) FROM execution.run WHERE target_id = $1) AS run_count,
                to_jsonb(ARRAY(
                    SELECT summary FROM execution.run WHERE target_id = $1
                    ORDER BY created_at DESC, id DESC LIMIT 8
                )) AS runs,
                to_jsonb(ARRAY(
                    SELECT jsonb_build_object(
                        'revision', v.revision, 'reason', v.reason, 'digest', v.digest,
                        'created_at', v.created_at, 'actor', p.display_name
                    )
                    FROM (
                        SELECT revision, reason, digest, created_at, actor_id
                        FROM specification.revision WHERE target_id = $1
                        ORDER BY revision DESC LIMIT 8
                    ) v JOIN access.principal p ON p.id = v.actor_id
                    ORDER BY v.revision DESC
                )) AS revisions,
                (SELECT q.id FROM unnest($2::uuid[]) WITH ORDINALITY AS q(id, ord)
                 WHERE (SELECT r.id FROM execution.run r
                        WHERE r.target_id = $1 AND r.id = q.id) IS NOT NULL
                 ORDER BY q.ord LIMIT 1) AS selected_run
             FROM access.target t WHERE t.id = $1",
        )
        .bind(self.target)
        .bind(requested_runs)
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        if requested_runs.is_empty() {
            history.selected_run = history.runs.first().map(|run| run.id);
        }
        Ok(history)
    }
}
