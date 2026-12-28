//! A Coordinator can resume a wait after restart. A review may already have
//! called a provider, so it is claimed once and never resumed automatically.

use crate::{Command, Error, Result, Scope};
use airstrike_model::{Access, Run};
use sqlx::types::Json;
use uuid::Uuid;

#[derive(Clone, Debug, Eq, PartialEq, sqlx::FromRow)]
pub struct Iteration {
    pub message_id: Uuid,
    pub run_id: Uuid,
    pub grant_digest: String,
    pub target_revision: i32,
}

impl Scope {
    /// The first launch and its checkpoint commit together. The optional
    /// follow-up consumes that checkpoint in the same transaction as its Run.
    pub async fn create_iteration_run(
        &self,
        cmd: &Command,
        expected_definition_revision: i32,
        run: &Run,
        message_id: Uuid,
        grant_digest: &str,
    ) -> Result<Run> {
        let (mut tx, target) = self.write_as(Access::Operator, false).await?;
        if let Some(response) = self.replay(&mut tx, Some(cmd)).await? {
            return Ok(response);
        }
        if run.plan.revision != expected_definition_revision {
            return Err(Error::Conflict(
                "Plan revision changed. Refresh the preview.".into(),
            ));
        }
        if grant_digest.trim().is_empty() {
            return Err(Error::Invalid("Missing iteration grant digest.".into()));
        }
        self.insert_run(&mut tx, &target, run, run.parent_run_id)
            .await?;
        let change = if let Some(parent) = run.parent_run_id {
            sqlx::query(
                "UPDATE agent.iteration i SET phase = 'consumed', child_run_id = $3
                 FROM agent.message m, execution.run r
                 WHERE i.target_id = $1 AND i.message_id = $2 AND i.phase = 'reviewing'
                   AND i.run_id = $4 AND i.grant_digest = $5 AND i.target_revision = $6
                   AND i.actor_id = $7 AND i.actor_role = $8
                   AND m.target_id = i.target_id AND m.id = i.message_id AND m.status = 'running'
                   AND r.target_id = i.target_id AND r.id = i.run_id AND r.status = 'finished'
                   AND r.summary -> 'scope' = $9",
            )
            .bind(self.target)
            .bind(message_id)
            .bind(run.id)
            .bind(parent)
            .bind(grant_digest)
            .bind(target.revision - 1)
            .bind(self.actor)
            .bind(target.access.to_string())
            .bind(Json(&run.plan.scope))
            .execute(&mut *tx)
            .await?
        } else {
            sqlx::query(
                "INSERT INTO agent.iteration
                     (target_id, message_id, run_id, grant_digest, target_revision)
                 SELECT target_id, id, $3, $4, $5 FROM agent.message
                 WHERE target_id = $1 AND id = $2 AND actor_id = $6
                   AND role = 'user' AND status = 'running'",
            )
            .bind(self.target)
            .bind(message_id)
            .bind(run.id)
            .bind(grant_digest)
            .bind(target.revision)
            .bind(self.actor)
            .execute(&mut *tx)
            .await?
        };
        if change.rows_affected() != 1 {
            return Err(Error::Conflict(
                "Iteration no longer matches the active request, grants or plan.".into(),
            ));
        }
        self.finish(tx, Some(cmd), run.clone()).await
    }

    /// The requester or a Target owner can inspect the wait during recovery.
    /// A terminal message always disables resumption, even after a crash.
    pub async fn waiting_iteration(&self, message_id: Uuid) -> Result<Option<Iteration>> {
        let (mut tx, _) = self.read_as(Access::Operator).await?;
        let waiting = sqlx::query_as(
            "SELECT i.message_id, i.run_id, i.grant_digest, i.target_revision
             FROM agent.iteration i JOIN agent.message m
               ON m.target_id = i.target_id AND m.id = i.message_id
             WHERE i.target_id = $1 AND i.message_id = $2 AND i.phase = 'waiting'
               AND m.status = 'running' AND m.role = 'user'",
        )
        .bind(self.target)
        .bind(message_id)
        .fetch_optional(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(waiting)
    }

    /// Commit the exclusive claim before contacting the provider. The caller
    /// compares the returned digest to current external grants before dispatch.
    pub async fn claim_iteration(&self, message_id: Uuid) -> Result<Option<Iteration>> {
        let (mut tx, target) = self.write_as(Access::Operator, false).await?;
        let claimed = sqlx::query_as(
            "UPDATE agent.iteration i SET phase = 'reviewing'
             FROM agent.message m, execution.run r
             WHERE i.target_id = $1 AND i.message_id = $2 AND i.phase = 'waiting'
               AND i.actor_id = $3 AND i.actor_role = $4 AND i.target_revision = $5
               AND m.target_id = i.target_id AND m.id = i.message_id AND m.status = 'running'
               AND r.target_id = i.target_id AND r.id = i.run_id AND r.status = 'finished'
             RETURNING i.message_id, i.run_id, i.grant_digest, i.target_revision",
        )
        .bind(self.target)
        .bind(message_id)
        .bind(self.actor)
        .bind(target.access.to_string())
        .bind(target.revision)
        .fetch_optional(&mut *tx)
        .await?;
        self.finish(tx, None, ()).await?;
        Ok(claimed)
    }

    /// Stop further review or follow-up launches. Already committed Runs keep
    /// their own independent controls.
    pub async fn interrupt_iteration(&self, message_id: Uuid) -> Result<()> {
        let (mut tx, target) = self.write_as(Access::Operator, false).await?;
        if target.access != Access::Owner {
            let actor: Uuid = sqlx::query_scalar(
                "SELECT actor_id FROM agent.message WHERE target_id = $1 AND id = $2",
            )
            .bind(self.target)
            .bind(message_id)
            .fetch_one(&mut *tx)
            .await?;
            if actor != self.actor {
                return Err(Error::Forbidden);
            }
        }
        sqlx::query(
            "UPDATE agent.iteration SET phase = 'canceled'
             WHERE target_id = $1 AND message_id = $2 AND phase IN ('waiting', 'reviewing')",
        )
        .bind(self.target)
        .bind(message_id)
        .execute(&mut *tx)
        .await?;
        self.finish(tx, None, ()).await
    }
}
