//! Working definitions are immutable snapshots. The Target points to one
//! revision and all domain projections are created by the revision trigger.

use crate::{Command, Error, Result, Scope, Store, Tx};
use airstrike_model::{
    Access, CreateTarget, Definition, Revision, SaveDefinition, Target, TargetDetail, UpdateTarget,
    digest,
};
use serde_json::{Value, json};
use sqlx::types::Json;
use uuid::Uuid;

fn details(description: &str, source_revision: &str) -> Value {
    json!({"description":description, "source_revision":source_revision})
}

impl Store {
    pub async fn create_target(
        &self,
        actor: Uuid,
        cmd: &Command,
        req: &CreateTarget,
        definition: &Definition,
    ) -> Result<Target> {
        let mut tx = self.begin(actor, None, false).await?;
        if let Some(response) = cmd.reserve(&mut tx, actor, None).await? {
            return Ok(response);
        }
        let scope = self.scope(actor, Uuid::now_v7());
        sqlx::query("SELECT set_config('airstrike.target_id', $1, true)")
            .bind(scope.target.to_string())
            .execute(&mut *tx)
            .await?;
        sqlx::query("SELECT access.create_target($1,$2,$3,$4)")
            .bind(scope.target)
            .bind(&req.name)
            .bind(&req.source)
            .bind(details(&req.description, &req.source_revision))
            .execute(&mut *tx)
            .await?;
        scope.enroll(&mut tx, None, definition).await?;
        scope
            .insert_revision(&mut tx, 1, "Target created", definition)
            .await?;
        scope.advance(&mut tx, 0).await?;
        let target = scope.target_in(&mut tx, Access::Owner).await?;
        scope
            .event(&mut tx, "target.created", None, json!({"revision":1}))
            .await?;

        // The idempotency key lives outside the newly created Target.
        sqlx::query("SELECT set_config('airstrike.target_id', '', true)")
            .execute(&mut *tx)
            .await?;
        cmd.complete(&mut tx, actor, None, &target).await?;
        tx.commit().await?;
        Ok(target)
    }
}

fn next_revision(current: &Target, expected: i32) -> Result<i32> {
    if current.revision != expected {
        return Err(Error::Conflict(
            "Target changed. Reload before saving.".into(),
        ));
    }
    expected
        .checked_add(1)
        .ok_or_else(|| Error::Conflict("Target revision exhausted".into()))
}

impl Scope {
    /// Changes to Target metadata advance the same optimistic revision as
    /// definition edits, invalidating stale previews even when cases are unchanged.
    pub async fn update_target(&self, cmd: &Command, req: &UpdateTarget) -> Result<Target> {
        let (mut tx, current) = self.write_as(Access::Owner, true).await?;
        if let Some(response) = self.replay(&mut tx, Some(cmd)).await? {
            return Ok(response);
        }
        let revision = next_revision(&current, req.revision)?;
        let (kind, reason) = match (current.archived, req.archived) {
            (true, true) => {
                return Err(Error::Conflict(
                    "Restore the archived Target before editing".into(),
                ));
            }
            (true, false) => ("target.restored", "Target restored"),
            (false, true) => {
                self.prepare_archive(&mut tx).await?;
                ("target.archived", "Target archived")
            }
            (false, false) => ("target.updated", "Target metadata updated"),
        };

        let definition = self.definition_in(&mut tx, req.revision).await?;
        // RLS admits a new definition only while the Target is active.
        // The head foreign key is deferred until this transaction commits.
        if !current.archived {
            self.insert_revision(&mut tx, revision, reason, &definition)
                .await?;
        }
        let result = sqlx::query(
            "UPDATE access.target SET revision=revision+1, name=$3, source=$4, details=$5,
                    deleted_at=CASE WHEN $6 THEN clock_timestamp() END
             WHERE id=$1 AND revision=$2",
        )
        .bind(self.target)
        .bind(req.revision)
        .bind(&req.name)
        .bind(&req.source)
        .bind(details(&req.description, &req.source_revision))
        .bind(req.archived)
        .execute(&mut *tx)
        .await?;
        if result.rows_affected() != 1 {
            return Err(Error::Conflict("Target revision changed".into()));
        }
        if current.archived {
            self.insert_revision(&mut tx, revision, reason, &definition)
                .await?;
        }
        let target = self.target_in(&mut tx, Access::Owner).await?;
        self.event(&mut tx, kind, None, json!({"revision":revision}))
            .await?;
        self.finish(tx, Some(cmd), target).await
    }

    async fn prepare_archive(&self, tx: &mut Tx) -> Result<()> {
        self.require_idle(tx).await?;
        let active_turn: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT FROM agent.message
             WHERE target_id=$1 AND status IN ('queued','running'))",
        )
        .bind(self.target)
        .fetch_one(&mut **tx)
        .await?;
        if active_turn {
            return Err(Error::Conflict(
                "Wait for active agent turns to finish".into(),
            ));
        }
        // An old scheduler must not resume if the owner restores quickly.
        sqlx::query(
            "UPDATE execution.lease SET expires_at=clock_timestamp()
             WHERE target_id=$1 AND expires_at>clock_timestamp()",
        )
        .bind(self.target)
        .execute(&mut **tx)
        .await?;
        Ok(())
    }

    pub async fn save_definition(
        &self,
        cmd: &Command,
        req: &SaveDefinition,
    ) -> Result<TargetDetail> {
        self.save_definition_as(cmd, req, Access::Operator).await
    }

    /// Recheck any stronger role required by the caller under the Target lock.
    /// Membership can change while an Agent prepares the proposed edits.
    pub async fn save_definition_as(
        &self,
        cmd: &Command,
        req: &SaveDefinition,
        minimum: Access,
    ) -> Result<TargetDetail> {
        let (mut tx, current) = self.write_as(minimum.max(Access::Operator), false).await?;
        if let Some(response) = self.replay(&mut tx, Some(cmd)).await? {
            return Ok(response);
        }
        let revision = next_revision(&current, req.revision)?;
        let before = self.definition_in(&mut tx, current.revision).await?;
        let next = &req.definition;
        if before.hosts != next.hosts || before.resources != next.resources {
            if current.access != Access::Owner {
                return Err(Error::Forbidden);
            }
            self.require_idle(&mut tx).await?;
            if before.hosts != next.hosts {
                self.enroll(&mut tx, Some(&before), next).await?;
            }
        }
        self.insert_revision(&mut tx, revision, &req.reason, next)
            .await?;
        self.advance(&mut tx, current.revision).await?;
        let target = self.target_in(&mut tx, Access::Operator).await?;
        self.event(
            &mut tx,
            "definition.saved",
            None,
            json!({"revision":revision}),
        )
        .await?;
        self.finish(
            tx,
            Some(cmd),
            TargetDetail {
                target,
                definition: next.clone(),
            },
        )
        .await
    }

    async fn require_idle(&self, tx: &mut Tx) -> Result<()> {
        let busy: bool = sqlx::query_scalar(
            "SELECT EXISTS (
                SELECT FROM execution.run WHERE target_id = $1
                  AND status IN ('queued','running','stopping','stopped','aborting')
             ) OR EXISTS (SELECT FROM execution.pending_quarantine WHERE target_id = $1)",
        )
        .bind(self.target)
        .fetch_one(&mut **tx)
        .await?;
        if busy {
            return Err(Error::Conflict(
                "Finish active runs and release quarantined resources first".into(),
            ));
        }
        Ok(())
    }

    pub async fn detail(&self) -> Result<TargetDetail> {
        let (mut tx, target) = self.read_as(Access::Viewer).await?;
        let definition = self.definition_in(&mut tx, target.revision).await?;
        tx.commit().await?;
        Ok(TargetDetail { target, definition })
    }

    pub async fn definition(&self, revision: i32) -> Result<Definition> {
        let mut tx = self.read().await?;
        let definition = self.definition_in(&mut tx, revision).await?;
        tx.commit().await?;
        Ok(definition)
    }

    async fn definition_in(&self, tx: &mut Tx, revision: i32) -> Result<Definition> {
        let Json(definition) = sqlx::query_scalar(
            "SELECT definition FROM specification.revision
             WHERE target_id = $1 AND revision = $2",
        )
        .bind(self.target)
        .bind(revision)
        .fetch_one(&mut **tx)
        .await?;
        Ok(definition)
    }

    pub async fn revisions(&self) -> Result<Vec<Revision>> {
        let mut tx = self.read().await?;
        let rows = sqlx::query_scalar::<_, Json<Revision>>(
            "SELECT to_jsonb(r) FROM (
                SELECT v.revision, v.reason, v.created_at, v.digest, p.display_name AS actor
                FROM specification.revision v JOIN access.principal p ON p.id = v.actor_id
                WHERE v.target_id = $1
             ) r ORDER BY r.revision DESC",
        )
        .bind(self.target)
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(rows.into_iter().map(|Json(row)| row).collect())
    }

    async fn insert_revision(
        &self,
        tx: &mut Tx,
        revision: i32,
        reason: &str,
        definition: &Definition,
    ) -> Result<()> {
        sqlx::query(
            "INSERT INTO specification.revision (target_id,revision,actor_id,reason,definition,digest)
             VALUES ($1,$2,$3,$4,$5,$6)",
        )
        .bind(self.target)
        .bind(revision)
        .bind(self.actor)
        .bind(reason)
        .bind(Json(definition))
        .bind(digest(definition))
        .execute(&mut **tx)
        .await?;
        Ok(())
    }

    async fn advance(&self, tx: &mut Tx, base: i32) -> Result<()> {
        let result = sqlx::query(
            "UPDATE access.target SET revision = revision + 1
             WHERE id = $1 AND revision = $2",
        )
        .bind(self.target)
        .bind(base)
        .execute(&mut **tx)
        .await?;
        if result.rows_affected() != 1 {
            return Err(Error::Conflict("Target revision changed".into()));
        }
        Ok(())
    }
}
