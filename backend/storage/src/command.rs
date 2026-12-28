//! Replay belongs to the transaction that applies the change. An interrupted
//! transaction rolls back both its request reservation and its side effects.

use crate::{Error, Result, Scope, Store, Tx};
use airstrike_model::{Access, digest};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;
use sqlx::types::Json;
use uuid::Uuid;

/// Use an operation that includes the endpoint path and resource IDs, and
/// hash the client request before adding generated IDs, timestamps or plans.
#[derive(Clone, Debug)]
pub struct Command {
    operation: String,
    key: Uuid,
    digest: String,
}

impl Command {
    pub fn new(
        operation: impl Into<String>,
        key: Uuid,
        request: &(impl Serialize + ?Sized),
    ) -> Result<Self> {
        let operation = operation.into();
        if operation.trim().is_empty() || key.is_nil() {
            return Err(Error::Invalid(
                "Expected an operation and idempotency key".into(),
            ));
        }
        Ok(Self {
            operation,
            key,
            digest: digest(&serde_json::to_value(request)?),
        })
    }

    async fn lookup<T: DeserializeOwned>(
        &self,
        tx: &mut Tx,
        actor: Uuid,
        target: Option<Uuid>,
    ) -> Result<Option<T>> {
        // Target creation is the sole unscoped command. Refuse to replay its
        // payload once the actor loses membership in the created Target.
        let record: Option<(String, Option<Value>, bool)> = sqlx::query_as(
            "SELECT request_digest, response, target_id IS NOT NULL OR EXISTS (
                SELECT 1 FROM access.target t WHERE t.id = (c.response->>'id')::uuid
             ) FROM audit.command c
             WHERE actor_id=$1 AND target_id IS NOT DISTINCT FROM $2
               AND operation=$3 AND request_key=$4",
        )
        .bind(actor)
        .bind(target)
        .bind(&self.operation)
        .bind(self.key.to_string())
        .fetch_optional(&mut **tx)
        .await?;
        let Some((stored_digest, response, authorized)) = record else {
            return Ok(None);
        };
        if !authorized {
            return Err(Error::NotFound);
        }
        if self.digest != stored_digest {
            return Err(Error::Conflict(
                "Idempotency key already used for a different request".into(),
            ));
        }
        let response =
            response.ok_or_else(|| Error::Conflict("Command is still pending".into()))?;
        Ok(Some(serde_json::from_value(response)?))
    }

    pub(super) async fn reserve<T: DeserializeOwned>(
        &self,
        tx: &mut Tx,
        actor: Uuid,
        target: Option<Uuid>,
    ) -> Result<Option<T>> {
        let inserted = sqlx::query(
            "INSERT INTO audit.command (actor_id, target_id, operation, request_key, request_digest)
             VALUES ($1,$2,$3,$4,$5)
             ON CONFLICT (actor_id, target_id, operation, request_key) DO NOTHING",
        )
        .bind(actor)
        .bind(target)
        .bind(&self.operation)
        .bind(self.key.to_string())
        .bind(&self.digest)
        .execute(&mut **tx)
        .await?;
        if inserted.rows_affected() == 1 {
            return Ok(None);
        }
        // A competing insert has settled by now. READ COMMITTED makes its
        // response visible to this separate statement.
        match self.lookup(tx, actor, target).await? {
            Some(response) => Ok(Some(response)),
            None => Err(Error::Conflict("Unable to reserve request key".into())),
        }
    }

    pub(super) async fn complete<T: Serialize>(
        &self,
        tx: &mut Tx,
        actor: Uuid,
        target: Option<Uuid>,
        response: &T,
    ) -> Result<()> {
        let result = sqlx::query(
            "UPDATE audit.command SET response=$6
             WHERE actor_id=$1 AND target_id IS NOT DISTINCT FROM $2
               AND operation=$3 AND request_key=$4 AND request_digest=$5 AND response IS NULL",
        )
        .bind(actor)
        .bind(target)
        .bind(&self.operation)
        .bind(self.key.to_string())
        .bind(&self.digest)
        .bind(Json(response))
        .execute(&mut **tx)
        .await?;
        if result.rows_affected() != 1 {
            return Err(Error::Conflict("Command reservation lost".into()));
        }
        Ok(())
    }
}

impl Store {
    /// Check previously completed requests before performing expensive work.
    /// The matching write also reserves the command to handle concurrent calls.
    pub async fn lookup<T: DeserializeOwned>(
        &self,
        actor: Uuid,
        target: Option<Uuid>,
        cmd: &Command,
    ) -> Result<Option<T>> {
        let mut tx = self.begin(actor, target, true).await?;
        if let Some(id) = target {
            self.scope(actor, id)
                .target_in(&mut tx, Access::Operator)
                .await?;
        }
        let result = cmd.lookup(&mut tx, actor, target).await?;
        tx.commit().await?;
        Ok(result)
    }
}

impl Scope {
    /// Replay an authorized command before checking a revision that may have
    /// advanced because the original request succeeded.
    pub async fn lookup<T: DeserializeOwned>(&self, cmd: &Command) -> Result<Option<T>> {
        self.store.lookup(self.actor, Some(self.target), cmd).await
    }

    /// Reserve an external action such as a Host probe or a turn interruption.
    /// Dispatch only on `Ok(None)` after local validation. Concurrent attempts
    /// see a conflict while the outcome is unknown, even after process restart.
    pub async fn begin_effect<T: DeserializeOwned>(&self, cmd: &Command) -> Result<Option<T>> {
        let mut tx = self.write().await?;
        let response = self.replay(&mut tx, Some(cmd)).await?;
        self.finish(tx, None, ()).await?;
        Ok(response)
    }

    /// Complete an external action exactly once. Store expected failure outcomes
    /// in the same serializable response type so retries can reproduce them.
    pub async fn finish_effect<T: Serialize>(&self, cmd: &Command, response: T) -> Result<T> {
        let tx = self.write().await?;
        self.finish(tx, Some(cmd), response).await
    }

    pub(super) async fn replay<T: DeserializeOwned>(
        &self,
        tx: &mut Tx,
        cmd: Option<&Command>,
    ) -> Result<Option<T>> {
        match cmd {
            Some(cmd) => cmd.reserve(tx, self.actor, Some(self.target)).await,
            None => Ok(None),
        }
    }

    pub(super) async fn finish<T: Serialize>(
        &self,
        mut tx: Tx,
        cmd: Option<&Command>,
        response: T,
    ) -> Result<T> {
        if let Some(cmd) = cmd {
            cmd.complete(&mut tx, self.actor, Some(self.target), &response)
                .await?;
        }
        // A large state transition can outlast its lease. Fail closed even
        // if the next scheduler is still waiting for our Target lock.
        if let Some(lease) = self.lease {
            self.check_lease(&mut tx, lease).await?;
        }
        tx.commit().await?;
        Ok(response)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn replay_identity_ignores_object_order_and_requires_a_key() {
        let key = Uuid::now_v7();
        let left = Command::new("save", key, &json!({"b": 2, "a": 1})).unwrap();
        let right = Command::new("save", key, &json!({"a": 1, "b": 2})).unwrap();
        assert_eq!(left.digest, right.digest);
        assert_ne!(
            left.digest,
            Command::new("save", key, &json!({"a": 1})).unwrap().digest
        );
        assert!(Command::new("save", Uuid::nil(), &()).is_err());
        assert!(Command::new(" ", key, &()).is_err());
    }
}
