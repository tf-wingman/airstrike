//! Durable chat, private provider bindings and incident history.

use crate::{Command, Error, Result, Scope, Tx};
use airstrike_model::{
    Access, Incident, IncidentCommand, IncidentStatus, Message, MessageRole, MessageStatus,
};
use chrono::Utc;
use serde_json::{Value, json};
use sqlx::types::Json;
use uuid::Uuid;

impl Scope {
    /// Preserve insertion order when provider updates arrive after a later message.
    pub async fn messages(&self, agent: Option<&str>) -> Result<Vec<Message>> {
        self.list_messages(agent, false).await
    }

    /// Fetch only outstanding turns for reconciliation after restart.
    pub async fn active_messages(&self) -> Result<Vec<Message>> {
        self.list_messages(None, true).await
    }

    async fn list_messages(&self, agent: Option<&str>, active_only: bool) -> Result<Vec<Message>> {
        let mut tx = self.read().await?;
        let records: Vec<Json<Message>> = sqlx::query_scalar(
            "SELECT data FROM agent.message
             WHERE target_id = $1 AND ($2::text IS NULL OR agent_key = $2)
             AND (NOT $3 OR status IN ('queued', 'running'))
             ORDER BY sequence",
        )
        .bind(self.target)
        .bind(agent)
        .bind(active_only)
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
        self.insert_message(&mut tx, message).await?;
        self.finish(tx, cmd, message.clone()).await
    }

    async fn insert_message(&self, tx: &mut Tx, message: &Message) -> Result<()> {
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
        .execute(&mut **tx)
        .await?;
        self.event(
            tx,
            "message.added",
            None,
            json!({"id": message.id, "status": message.status}),
        )
        .await?;
        Ok(())
    }

    /// Apply a provider receipt or reconciliation to the current message.
    /// Never hold this transaction open while talking to a provider.
    pub async fn update_message(
        &self,
        id: Uuid,
        edit: impl FnOnce(&mut Message) -> Result<()> + Send,
    ) -> Result<Message> {
        self.edit_turn(id, None, edit).await
    }

    /// Commit the original turn's completion, its assistant reply and both
    /// events together. A failed insert leaves the turn available to reconcile.
    pub async fn finish_turn(
        &self,
        id: Uuid,
        reply: &Message,
        edit: impl FnOnce(&mut Message) -> Result<()> + Send,
    ) -> Result<Message> {
        self.edit_turn(id, Some(reply), edit).await
    }

    async fn edit_turn(
        &self,
        id: Uuid,
        reply: Option<&Message>,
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
        if let Some(reply) = reply {
            check_reply(&before, &message, reply)?;
        } else if message == before {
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
        if let Some(reply) = reply {
            self.insert_message(&mut tx, reply).await?;
        }
        self.finish(tx, None, message).await
    }

    pub async fn incident(&self, id: Uuid) -> Result<Incident> {
        let mut tx = self.read().await?;
        let Json(incident) = sqlx::query_scalar(
            "SELECT data FROM recovery.incident WHERE target_id = $1 AND id = $2",
        )
        .bind(self.target)
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(incident)
    }

    pub async fn incidents(&self) -> Result<Vec<Incident>> {
        let mut tx = self.read().await?;
        let records: Vec<Json<Incident>> = sqlx::query_scalar(
            "SELECT data FROM recovery.incident
             WHERE target_id = $1 ORDER BY created_at DESC, id DESC",
        )
        .bind(self.target)
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(records.into_iter().map(|Json(incident)| incident).collect())
    }

    pub async fn create_incident(&self, incident: &Incident) -> Result<Incident> {
        let (mut tx, target) = self.write_as(Access::Operator, false).await?;
        if incident.target_id != self.target {
            return Err(Error::NotFound);
        }
        check_decisions(None, incident, target.access)?;
        if incident.id.is_nil() || incident.revision != 1 {
            return Err(Error::Invalid(
                "Invalid initial incident identity or revision.".into(),
            ));
        }
        sqlx::query(
            "INSERT INTO recovery.incident (target_id, id, run_id, job_id, revision, status, data)
             VALUES ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(self.target)
        .bind(incident.id)
        .bind(incident.run_id)
        .bind(incident.job_id)
        .bind(incident.revision)
        .bind(incident.status.to_string())
        .bind(Json(incident))
        .execute(&mut *tx)
        .await?;
        self.event(
            &mut tx,
            "incident.created",
            Some(incident.run_id),
            json!({"id": incident.id, "revision": incident.revision, "status": incident.status}),
        )
        .await?;
        self.finish(tx, None, incident.clone()).await
    }

    /// The controller checks its expected revision and authority inside the
    /// callback. Preserve all prior actions and the original affected work.
    pub async fn update_incident(
        &self,
        id: Uuid,
        cmd: &Command,
        edit: impl FnOnce(&mut Incident) -> Result<()> + Send,
    ) -> Result<Incident> {
        self.edit_incident(id, cmd, None, edit).await
    }

    /// Bind a proposal or decision to the Target revision it was reviewed
    /// against. A completed request still replays after the Target changes.
    pub async fn update_incident_at(
        &self,
        id: Uuid,
        cmd: &Command,
        target_revision: i32,
        edit: impl FnOnce(&mut Incident) -> Result<()> + Send,
    ) -> Result<Incident> {
        self.edit_incident(id, cmd, Some(target_revision), edit)
            .await
    }

    async fn edit_incident(
        &self,
        id: Uuid,
        cmd: &Command,
        target_revision: Option<i32>,
        edit: impl FnOnce(&mut Incident) -> Result<()> + Send,
    ) -> Result<Incident> {
        let (mut tx, target) = self.write_as(Access::Operator, false).await?;
        if let Some(response) = self.replay(&mut tx, Some(cmd)).await? {
            return Ok(response);
        }
        if target_revision.is_some_and(|revision| revision != target.revision) {
            return Err(Error::Conflict(
                "Target revision changed. Review the incident again.".into(),
            ));
        }
        let Json(before): Json<Incident> = sqlx::query_scalar(
            "SELECT data FROM recovery.incident WHERE target_id = $1 AND id = $2 FOR UPDATE",
        )
        .bind(self.target)
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
        let mut incident = before.clone();
        edit(&mut incident)?;
        if incident == before {
            return self.finish(tx, Some(cmd), incident).await;
        }
        let revision = next_incident_revision(&before, &incident, target.access)?;
        incident.revision = revision;
        incident.updated_at = Utc::now();
        // Deserializing an earlier action fills newly introduced defaults.
        // Keep its original JSON intact and append only the new entries.
        let appended = &incident.actions[before.actions.len()..];
        let result = sqlx::query(
            "UPDATE recovery.incident SET revision = $4, status = $5,
                 data = jsonb_set($6::jsonb, '{actions}', (data -> 'actions') || $7::jsonb)
             WHERE target_id = $1 AND id = $2 AND revision = $3",
        )
        .bind(self.target)
        .bind(id)
        .bind(before.revision)
        .bind(revision)
        .bind(incident.status.to_string())
        .bind(Json(&incident))
        .bind(Json(appended))
        .execute(&mut *tx)
        .await?;
        if result.rows_affected() != 1 {
            return Err(Error::Conflict(
                "Incident revision changed. Refresh the incident.".into(),
            ));
        }
        self.event(
            &mut tx,
            "incident.updated",
            Some(incident.run_id),
            json!({"id": id, "revision": revision, "status": incident.status}),
        )
        .await?;
        self.finish(tx, Some(cmd), incident).await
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
        self.finish(tx, None, ()).await
    }
}

// Recheck authority inside the transaction. Prior owner decisions can stay in
// the timeline when an operator adds a note or investigates a later event.
fn check_decisions(before: Option<&Incident>, incident: &Incident, access: Access) -> Result<()> {
    use IncidentCommand::{Approve, Deny, Dismiss, Resolve};
    use IncidentStatus::{Approved, Dismissed, Resolved};
    if access == Access::Owner {
        return Ok(());
    }
    let prior_actions = before.map_or(0, |i| i.actions.len());
    let owner_action = incident
        .actions
        .iter()
        .skip(prior_actions)
        .any(|action| matches!(action.command, Approve | Deny | Dismiss | Resolve));
    let owner_status = matches!(incident.status, Approved | Dismissed | Resolved)
        && before
            .is_none_or(|i| i.status != incident.status || i.resolution != incident.resolution);
    if owner_action || owner_status {
        return Err(Error::Forbidden);
    }
    Ok(())
}

fn next_incident_revision(before: &Incident, incident: &Incident, access: Access) -> Result<i32> {
    if incident.id != before.id
        || incident.target_id != before.target_id
        || incident.run_id != before.run_id
        || incident.job_id != before.job_id
        || incident.created_at != before.created_at
        || !incident.actions.starts_with(&before.actions)
    {
        return Err(Error::Invalid(
            "Incident identity and prior actions are immutable.".into(),
        ));
    }
    check_decisions(Some(before), incident, access)?;
    let revision = before
        .revision
        .checked_add(1)
        .ok_or_else(|| Error::Conflict("Incident revision exhausted.".into()))?;
    if incident.revision != before.revision && incident.revision != revision {
        return Err(Error::Conflict(
            "Incident revision changed. Refresh the incident.".into(),
        ));
    }
    Ok(revision)
}

fn check_reply(before: &Message, completed: &Message, reply: &Message) -> Result<()> {
    if !before.status.active() {
        return Err(Error::Conflict("This turn is no longer active.".into()));
    }
    if before.role != MessageRole::User
        || completed.status != MessageStatus::Completed
        || reply.status != MessageStatus::Completed
        || reply.role != MessageRole::Assistant
        || reply.reply_to != Some(before.id)
        || reply.target_id != before.target_id
        || reply.agent != before.agent
        || reply.actor != before.actor
    {
        return Err(Error::Invalid(
            "Reply does not match the active turn.".into(),
        ));
    }
    Ok(())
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
    fn a_reply_finishes_only_its_own_active_turn() {
        let pending = Message {
            id: Uuid::now_v7(),
            agent: "coordinator".into(),
            role: MessageRole::User,
            status: MessageStatus::Running,
            ..Default::default()
        };
        let completed = Message {
            status: MessageStatus::Completed,
            ..pending.clone()
        };
        let mut answer = Message {
            id: Uuid::now_v7(),
            reply_to: Some(pending.id),
            role: MessageRole::Assistant,
            ..completed.clone()
        };
        check_reply(&pending, &completed, &answer).unwrap();
        assert!(matches!(
            check_reply(&completed, &completed, &answer),
            Err(Error::Conflict(_))
        ));
        answer.agent = "analyst".into();
        assert!(matches!(
            check_reply(&pending, &completed, &answer),
            Err(Error::Invalid(_))
        ));
    }

    #[test]
    fn operators_can_review_prior_decisions_but_cannot_record_them() {
        let mut issue = Incident::default();
        for &command in &[
            IncidentCommand::Approve,
            IncidentCommand::Deny,
            IncidentCommand::Dismiss,
            IncidentCommand::Resolve,
        ] {
            issue.actions.push(airstrike_model::IncidentEntry {
                command,
                ..Default::default()
            });
            assert!(matches!(
                check_decisions(None, &issue, Access::Operator),
                Err(Error::Forbidden)
            ));
            check_decisions(None, &issue, Access::Owner).unwrap();
            let mut review = issue.clone();
            review.actions.push(Default::default());
            check_decisions(Some(&issue), &review, Access::Operator).unwrap();
        }
        issue.actions.clear();
        for status in [
            IncidentStatus::Approved,
            IncidentStatus::Dismissed,
            IncidentStatus::Resolved,
        ] {
            issue.status = status;
            assert!(matches!(
                check_decisions(None, &issue, Access::Operator),
                Err(Error::Forbidden)
            ));
        }
    }

    #[test]
    fn incident_actions_are_append_only_and_resolution_requires_an_owner() {
        let initial = Incident {
            revision: 1,
            actions: vec![Default::default()],
            ..Default::default()
        };
        let mut next = initial.clone();
        next.status = IncidentStatus::Resolved;
        next.resolution = "Verified".into();
        assert!(matches!(
            next_incident_revision(&initial, &next, Access::Operator),
            Err(Error::Forbidden)
        ));
        assert_eq!(
            next_incident_revision(&initial, &next, Access::Owner).unwrap(),
            2
        );
        next.actions.clear();
        assert!(matches!(
            next_incident_revision(&initial, &next, Access::Owner),
            Err(Error::Invalid(_))
        ));
        next.actions = initial.actions.clone();
        next.revision = 4;
        assert!(matches!(
            next_incident_revision(&initial, &next, Access::Owner),
            Err(Error::Conflict(_))
        ));
    }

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
