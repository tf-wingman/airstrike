//! Accept once, then keep the work alive even if the HTTP client disconnects.
//! The original message, provider thread and any actions retain one identity.

use airstrike_model::{Message, MessageStatus, SendMessage};
use airstrike_storage::{Command, Error, Result, Scope};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{Pending, provider::Failure};
use crate::{
    agents::{Agents, Mode, sanitize},
    dispatcher::Dispatcher,
};

impl Agents {
    pub async fn send(
        &self,
        scope: Scope,
        cmd: &Command,
        request: SendMessage,
        dispatcher: Dispatcher,
    ) -> Result<Message> {
        // Read the snapshot before checking for a retry. Otherwise a competing
        // copy could commit between the lookup and the read, making the same
        // request appear stale. add_message arbitrates simultaneous inserts.
        let detail = scope.detail().await?;
        if let Some(receipt) = scope.lookup(cmd).await? {
            return Ok(receipt);
        }
        let pending = Pending::new(scope.actor_id(), detail, request)?;
        // A previous user may have lost access while an operation was in flight.
        // Settle an orphaned active row before accepting a new one.
        self.recover(&scope).await?;
        let id = pending.message.id;
        let ticket = self.active.enter(id)?;
        let service = self.clone();
        let command = cmd.clone();
        let (notify, accepted) = oneshot::channel();
        tokio::spawn(async move {
            let result = scope.add_message(Some(&command), &pending.message).await;
            let first = result.as_ref().is_ok_and(|record| record.id == id);
            let _ = notify.send(result);
            if first
                && let Err(error) = pending
                    .run(service, &scope, &dispatcher, &ticket.cancel)
                    .await
            {
                record_failure(&scope, id, error).await;
            }
        });
        accepted.await.map_err(|_| {
            Error::Conflict(
                "Lost the chat acknowledgement. Retry with the same request key.".into(),
            )
        })?
    }
}

impl Pending {
    async fn run(
        mut self,
        service: Agents,
        scope: &Scope,
        dispatcher: &Dispatcher,
        cancel: &CancellationToken,
    ) -> std::result::Result<(), Failure> {
        let id = self.message.id;
        self.message = scope.update_message(id, mark_running).await?;
        if cancel.is_cancelled() {
            return Err(airstrike_providers::Error::Interrupted.into());
        }
        let completion = self.propose(&service, scope, cancel, None).await?;
        let (service, request, effects) = tokio::task::spawn_blocking(move || {
            let effects = self.stage(&service, completion);
            (service, self, effects)
        })
        .await
        .map_err(|_| Failure::failed("Failed to validate the proposed changes."))?;
        let effects = effects?;
        let iterate = request.mode == Mode::Iterate && effects.run.is_some();
        let reply = effects.apply(&request, scope, dispatcher, cancel).await?;
        if iterate {
            return service
                .continue_iteration(request.message, scope, dispatcher, cancel)
                .await;
        }
        request.finish(scope, &reply).await
    }

    pub(super) async fn finish(
        &self,
        scope: &Scope,
        reply: &Message,
    ) -> std::result::Result<(), Failure> {
        // A commit error may follow a completed run launch. Surface uncertainty
        // and let the user inspect the Target before requesting further work.
        scope
            .finish_turn(self.message.id, reply, |message| {
                if message.status != MessageStatus::Running {
                    return Err(Error::Conflict(
                        "The original turn has already settled.".into(),
                    ));
                }
                message.status = MessageStatus::Completed;
                Ok(())
            })
            .await
            .map_err(|_| {
                Failure(
                    MessageStatus::Uncertain,
                    "Could not confirm the final reply. Check Target history before retrying."
                        .into(),
                )
            })?;
        Ok(())
    }
}

fn mark_running(turn: &mut Message) -> Result<()> {
    if turn.status != MessageStatus::Queued {
        return Err(Error::Conflict(
            "The original turn was already submitted.".into(),
        ));
    }
    turn.status = MessageStatus::Running;
    Ok(())
}

pub(super) async fn record_failure(scope: &Scope, id: Uuid, Failure(status, error): Failure) {
    let result = scope
        .update_message(id, |turn| {
            if turn.status.active() {
                turn.status = status;
                turn.error = sanitize(&error);
            }
            Ok(())
        })
        .await;
    if result.is_err() {
        tracing::warn!(turn = %id, "Chat state requires reconciliation");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_queued_message_can_be_submitted() {
        let mut turn = Message::default();
        mark_running(&mut turn).unwrap();
        assert_eq!(turn.status, MessageStatus::Running);
        for status in MessageStatus::ALL {
            if *status != MessageStatus::Queued {
                turn.status = *status;
                assert!(mark_running(&mut turn).is_err());
                assert_eq!(turn.status, *status);
            }
        }
    }
}
