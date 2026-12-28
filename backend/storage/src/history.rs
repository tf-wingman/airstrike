//! Durable chat history and private provider bindings.

use crate::{Command, Error, Result, Scope, Tx};
use airstrike_model::{Message, MessageRole, MessageStatus};
use chrono::Utc;
use serde_json::{Value, json};
use sqlx::types::Json;
use uuid::Uuid;

impl Scope {
    /// Preserve insertion order when provider updates arrive after a later message.
    pub async fn messages(&self, agent: Option<&str>) -> Result<Vec<Message>> {
        let mut tx = self.read().await?;
        let records: Vec<Json<Message>> = sqlx::query_scalar(
            "SELECT data FROM agent.message
             WHERE target_id = $1 AND ($2::text IS NULL OR agent_key = $2)
             ORDER BY sequence",
        )
        .bind(self.target)
        .bind(agent)
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(records.into_iter().map(|Json(message)| message).collect())
    }

    /// Store a turn before dispatch. The active-message constraint arbitrates
    /// competing starts for the same Agent even across server processes.
    pub async fn add_message(&self, cmd: Option<&Command>, message: &Message) -> Result<Message> {
        let mut tx = self.write().await?;
        if let Some(response) = self.replay(&mut tx, cmd).await? {
            return Ok(response);
        }
        if message.target_id != self.target {
            return Err(Error::NotFound);
        }
        if message.actor != self.actor {
            return Err(Error::Forbidden);
        }
        if message.id.is_nil()
            || message.agent.trim().is_empty()
            || message.reply_to == Some(message.id)
        {
            return Err(Error::Invalid(
                "Invalid message identity or reply reference.".into(),
            ));
        }
        sqlx::query(
            "INSERT INTO agent.message
             (target_id, id, agent_key, actor_id, role, content, status, reply_to, data)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
        )
        .bind(self.target)
        .bind(message.id)
        .bind(&message.agent)
        .bind(message.actor)
        .bind(message.role.to_string())
        .bind(&message.content)
        .bind(message.status.to_string())
        .bind(message.reply_to)
        .bind(Json(message))
        .execute(&mut *tx)
        .await?;
        self.event(
            &mut tx,
            "message.added",
            None,
            json!({"id": message.id, "status": message.status}),
        )
        .await?;
        self.finish(tx, cmd, message.clone()).await
    }

    /// Apply a provider receipt or reconciliation to the current message.
    /// Never hold this transaction open while talking to a provider.
    pub async fn update_message(
        &self,
        id: Uuid,
        edit: impl FnOnce(&mut Message) -> Result<()> + Send,
    ) -> Result<Message> {
        let mut tx = self.write().await?;
        let Json(before): Json<Message> = sqlx::query_scalar(
            "SELECT data FROM agent.message WHERE target_id = $1 AND id = $2 FOR UPDATE",
        )
        .bind(self.target)
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
        let mut message = before.clone();
        edit(&mut message)?;
        if message == before {
            return self.finish(tx, None, message).await;
        }
        check_message_edit(&before, &message)?;
        message.updated_at = Utc::now();
        let result = sqlx::query(
            "UPDATE agent.message SET content = $3, status = $4, data = $5
             WHERE target_id = $1 AND id = $2",
        )
        .bind(self.target)
        .bind(id)
        .bind(&message.content)
        .bind(message.status.to_string())
        .bind(Json(&message))
        .execute(&mut *tx)
        .await?;
        if result.rows_affected() != 1 {
            return Err(Error::NotFound);
        }
        self.event(
            &mut tx,
            "message.updated",
            None,
            json!({"id": id, "status": message.status}),
        )
        .await?;
        self.finish(tx, None, message).await
    }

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

fn check_message_edit(before: &Message, message: &Message) -> Result<()> {
    if message.id != before.id
        || message.target_id != before.target_id
        || message.agent != before.agent
        || message.actor != before.actor
        || message.role != before.role
        || message.reply_to != before.reply_to
        || message.created_at != before.created_at
        || (before.role == MessageRole::User && before.content != message.content)
    {
        return Err(Error::Invalid(
            "Message identity and user prompts are immutable.".into(),
        ));
    }
    use MessageStatus::{Completed, Failed, Interrupted, Queued, Running, Uncertain};
    if matches!(before.status, Completed | Interrupted | Failed)
        || matches!(
            (before.status, message.status),
            (Running, Queued) | (Uncertain, Queued | Running)
        )
    {
        return Err(Error::Conflict(
            "This turn cannot be restarted or overwritten.".into(),
        ));
    }
    Ok(())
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
    fn reconnects_may_settle_an_uncertain_turn_without_dispatching_it_again() {
        let uncertain = Message {
            role: MessageRole::Assistant,
            status: MessageStatus::Uncertain,
            ..Default::default()
        };
        let mut answer = uncertain.clone();
        answer.status = MessageStatus::Running;
        assert!(matches!(
            check_message_edit(&uncertain, &answer),
            Err(Error::Conflict(_))
        ));
        answer.status = MessageStatus::Completed;
        answer.content = "settled".into();
        check_message_edit(&uncertain, &answer).unwrap();
        assert!(matches!(
            check_message_edit(&answer, &uncertain),
            Err(Error::Conflict(_))
        ));
    }

    #[test]
    fn updates_preserve_user_prompts_and_conversation_identity() {
        let prompt = Message {
            role: MessageRole::User,
            content: "original".into(),
            ..Default::default()
        };
        let mut edit = prompt.clone();
        edit.content.clear();
        assert!(matches!(
            check_message_edit(&prompt, &edit),
            Err(Error::Invalid(_))
        ));
        let mut edit = prompt.clone();
        edit.target_id = Uuid::now_v7();
        assert!(matches!(
            check_message_edit(&prompt, &edit),
            Err(Error::Invalid(_))
        ));
    }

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
