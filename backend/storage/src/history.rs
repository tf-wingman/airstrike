//! Private provider bindings.

use crate::{Error, Result, Scope, Tx};
use serde_json::{Value, json};
use uuid::Uuid;

impl Scope {
    /// Private provider state is available only to callers allowed to start a turn.
    pub async fn thread(&self, agent_key: &str, binding_key: &str) -> Result<Option<Value>> {
        let mut tx = self.write().await?;
        let binding = self.stored_thread(&mut tx, agent_key, binding_key).await?;
        tx.commit().await?;
        Ok(binding)
    }

    async fn stored_thread(
        &self,
        tx: &mut Tx,
        agent_key: &str,
        binding_key: &str,
    ) -> Result<Option<Value>> {
        let binding = sqlx::query_scalar(
            "SELECT binding FROM agent.thread
             WHERE target_id = $1 AND agent_key = $2 AND binding_key = $3",
        )
        .bind(self.target)
        .bind(agent_key)
        .bind(binding_key)
        .fetch_optional(&mut **tx)
        .await?;
        if let Some(value) = &binding {
            validate_thread(self.target, value)?;
        }
        Ok(binding)
    }

    /// Bind a trusted provider receipt once. Repeated events for this thread
    /// are harmless. A new conversation requires a distinct binding key.
    pub async fn set_thread(
        &self,
        agent_key: &str,
        binding_key: &str,
        thread: &Value,
    ) -> Result<()> {
        let mut tx = self.write().await?;
        validate_thread(self.target, thread)?;
        if agent_key.trim().is_empty() || binding_key.trim().is_empty() {
            return Err(Error::Invalid("missing agent or binding key".into()));
        }
        if let Some(existing) = self.stored_thread(&mut tx, agent_key, binding_key).await? {
            if existing != *thread {
                return Err(Error::Conflict("agent already has a bound thread".into()));
            }
        } else {
            let id: Uuid = sqlx::query_scalar(
                "INSERT INTO agent.thread (target_id, agent_key, binding_key, binding)
                 VALUES ($1, $2, $3, $4) RETURNING id",
            )
            .bind(self.target)
            .bind(agent_key)
            .bind(binding_key)
            .bind(thread)
            .fetch_one(&mut *tx)
            .await?;
            self.event(&mut tx, "thread.bound", None, json!({"id": id}))
                .await?;
        }
        tx.commit().await?;
        Ok(())
    }
}

// Store only the identifiers in the provider's Thread receipt. Do not accept
// a full provider configuration, credentials or a receipt from another Target.
fn validate_thread(target: Uuid, binding: &Value) -> Result<()> {
    let owner = binding.get("target_id").and_then(Value::as_str);
    if owner.and_then(|id| id.parse::<Uuid>().ok()) != Some(target)
        || binding.as_object().is_none_or(|object| object.len() != 4)
        || ["provider", "connection", "id"].iter().any(|key| {
            binding
                .get(key)
                .and_then(Value::as_str)
                .is_none_or(|value| value.trim().is_empty())
        })
    {
        return Err(Error::Invalid("invalid provider thread receipt".into()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_persist_complete_same_target_thread_identifiers() {
        let target = Uuid::now_v7();
        let receipt = json!({
            "provider": "codex",
            "target_id": target,
            "connection": "fingerprint",
            "id": "native-id",
        });
        validate_thread(target, &receipt).unwrap();
        assert!(validate_thread(Uuid::now_v7(), &receipt).is_err());
        for key in ["id", "connection", "provider", "target_id"] {
            let mut malformed = receipt.clone();
            malformed[key] = json!(" ");
            assert!(validate_thread(target, &malformed).is_err());
            malformed[key] = Value::Null;
            assert!(validate_thread(target, &malformed).is_err());
        }
        let mut sensitive = receipt;
        sensitive["credentials"] = json!("never persist");
        assert!(validate_thread(target, &sensitive).is_err());
    }
}
