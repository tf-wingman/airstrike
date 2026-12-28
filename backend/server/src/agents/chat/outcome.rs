//! Separate a visible response from the proposed state changes. A redacted
//! proposal cannot be safely executed because redaction can change selectors.

use airstrike_model::{Definition, LaunchScope, Message, MessageRole, MessageStatus};
use airstrike_storage::Scope;
use chrono::Utc;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{Pending, provider::Failure};
use crate::agents::{Agents, Mode, author, sanitize};

pub(super) struct Completion {
    pub(super) reply: Message,
    pub(super) changes: Option<Definition>,
    pub(super) launch: Option<LaunchScope>,
}

impl Pending {
    pub(super) async fn propose(
        &mut self,
        service: &Agents,
        scope: &Scope,
        cancel: &CancellationToken,
    ) -> Result<Completion, Failure> {
        let (outcome, model, effort) = match self.endorsement.take() {
            Some(action) => (action, String::new(), String::new()),
            None => {
                let response = self.ask(service, scope, cancel).await?;
                let outcome = self.decode(&response.text)?;
                (outcome, response.model, response.effort.unwrap_or_default())
            }
        };
        let now = Utc::now();
        Ok(Completion {
            reply: Message {
                id: Uuid::now_v7(),
                target_id: self.message.target_id,
                agent: self.message.agent.clone(),
                actor: self.message.actor,
                role: MessageRole::Assistant,
                status: MessageStatus::Completed,
                content: outcome.answer,
                model,
                effort,
                reply_to: Some(self.message.id),
                created_at: now,
                updated_at: now,
                ..Default::default()
            },
            changes: outcome.changes,
            launch: outcome.launch,
        })
    }

    pub(super) fn decode(&self, text: &str) -> Result<author::Outcome, Failure> {
        if text.len() > 1024 * 1024 {
            return Err(Failure::failed(
                "The Agent response exceeds the 1 MiB message limit.",
            ));
        }
        let safe = sanitize(text);
        if !matches!(self.mode, Mode::Chat | Mode::Review) && safe != text {
            return Err(Failure::failed(
                "The proposal contained protected text. No changes were made.",
            ));
        }
        author::parse(self.agent.role, self.mode, &safe, &self.detail.definition)
            .map_err(Failure::failed)
    }
}
