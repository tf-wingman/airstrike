//! Resume only a stored conversation. An interrupted or disconnected turn
//! can still produce a binding which we need to reconcile on the next call.

use std::time::Duration;

use airstrike_model::{Access, Agent, MessageStatus, Run, digest};
use airstrike_providers::{Error as ProviderError, Event, Reply, Thread};
use airstrike_storage::{Error, Scope};
use tokio::{sync::mpsc, time};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::Pending;
use crate::agents::{Agents, Mode, isolated::verify_settings};

#[derive(Debug)]
pub(super) struct Failure(pub MessageStatus, pub String);

impl Failure {
    pub(super) fn failed(message: impl Into<String>) -> Self {
        Self(MessageStatus::Failed, message.into())
    }
}

impl From<ProviderError> for Failure {
    fn from(error: ProviderError) -> Self {
        let status = if error.is_uncertain() {
            MessageStatus::Uncertain
        } else if error.is_interrupted() {
            MessageStatus::Interrupted
        } else {
            MessageStatus::Failed
        };
        Self(status, error.to_string())
    }
}

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        Self::failed(error.to_string())
    }
}

fn binding_key(target: Uuid, agent: &Agent) -> String {
    digest(&("chat.v1", target, &agent.key, agent.role, agent.provider))
}

impl Pending {
    pub(super) async fn authorized(&self, scope: &Scope) -> Result<(), Failure> {
        let current = scope.authorize(Access::Operator).await?;
        if current.revision != self.detail.target.revision
            || current.access != self.detail.target.access
        {
            if self.mode == Mode::Iterate {
                return Err(Failure::failed(
                    "The Target or access changed. Iteration stopped.",
                ));
            }
            // Direct outcomes have already been consumed by propose(). Even
            // a no-op receipt must still describe the user's saved selection.
            if self.message.model.is_empty() {
                return Err(Failure::failed(
                    "The Target or access changed. Review the current revision and try again.",
                ));
            }
        }
        if current.archived
            || current.id != self.message.target_id
            || scope.actor_id() != self.message.actor
            || (current.revision != self.detail.target.revision
                && !self.still_authorized(&scope.detail().await?))
        {
            return Err(Error::Forbidden.into());
        }
        Ok(())
    }

    pub(super) async fn ask(
        &self,
        service: &Agents,
        scope: &Scope,
        cancel: &CancellationToken,
        prior: Option<&Run>,
    ) -> Result<Reply, Failure> {
        self.authorized(scope).await?;
        let provider = service.connection(scope.target_id(), self.agent.provider)?;
        let key = binding_key(scope.target_id(), &self.agent);
        let mut request = match prior {
            Some(run) => self.review_request(run),
            None => self.context(service, scope).await,
        }
        .map_err(Failure::failed)?;
        request.thread = scope
            .thread(&self.agent.key, &key)
            .await?
            .map(serde_json::from_value)
            .transpose()
            .map_err(|_| ProviderError::Binding)?;
        let mut bound = request.thread.clone();
        self.authorized(scope).await?;

        let (events, mut incoming) = mpsc::unbounded_channel();
        let dispatch = provider.turn(request, cancel.clone(), Some(events));
        tokio::pin!(dispatch);
        let period = Duration::from_secs(2);
        let mut poll = time::interval_at(time::Instant::now() + period, period);
        poll.set_missed_tick_behavior(time::MissedTickBehavior::Skip);
        let mut stop = None;
        // Keep polling after cancellation until the provider confirms a
        // terminal state. Dropping this future could mask a live request.
        let answer = loop {
            tokio::select! {
                result = &mut dispatch => break result,
                Some(event) = incoming.recv() => {
                    if let Event::Thread(thread) = event
                        && stop.is_none()
                        && let Err(error) = self.receipt(scope, &key, &mut bound, thread).await
                    {
                        stop = Some(error);
                        cancel.cancel();
                    }
                },
                _ = poll.tick(), if !cancel.is_cancelled() => {
                    if let Err(error) = self.authorized(scope).await {
                        stop = Some(error);
                        cancel.cancel();
                    }
                }
            }
        };
        while let Ok(event) = incoming.try_recv() {
            if let Event::Thread(thread) = event
                && stop.is_none()
            {
                self.receipt(scope, &key, &mut bound, thread).await?;
            }
        }
        if matches!(answer, Err(ProviderError::Uncertain)) {
            return Err(ProviderError::Uncertain.into());
        }
        if let Some(error) = stop {
            return Err(error);
        }
        let reply = answer?;
        verify_settings(&reply.model, reply.effort.as_deref())?;
        self.receipt(scope, &key, &mut bound, reply.thread.clone())
            .await?;
        Ok(reply)
    }

    async fn receipt(
        &self,
        scope: &Scope,
        key: &str,
        bound: &mut Option<Thread>,
        thread: Thread,
    ) -> Result<(), Failure> {
        if thread.target_id != scope.target_id()
            || thread.provider != self.agent.provider.to_string()
            || bound.as_ref().is_some_and(|existing| existing != &thread)
        {
            return Err(ProviderError::Binding.into());
        }
        if bound.is_none() {
            let value = serde_json::to_value(&thread).map_err(|_| ProviderError::Protocol)?;
            scope
                .set_thread(&self.agent.key, key, &value)
                .await
                .map_err(|_| ProviderError::Uncertain)?;
            *bound = Some(thread);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_model::Provider;

    #[test]
    fn resumption_key_is_scoped_to_target_role_and_provider() {
        let target = Uuid::now_v7();
        let mut agent = crate::agents::defaults().remove(0);
        let original = binding_key(target, &agent);
        agent.model = "updated".into();
        agent.effort.clear();
        assert_eq!(original, binding_key(target, &agent));
        assert_ne!(original, binding_key(Uuid::now_v7(), &agent));
        agent.provider = Provider::Opencode;
        assert_ne!(original, binding_key(target, &agent));
        agent.provider = Provider::Codex;
        agent.role = airstrike_model::AgentRole::Analyst;
        assert_ne!(original, binding_key(target, &agent));
    }

    #[test]
    fn provider_disconnects_are_distinct_from_confirmed_cancellation() {
        for (error, status) in [
            (ProviderError::Interrupted, MessageStatus::Interrupted),
            (ProviderError::Uncertain, MessageStatus::Uncertain),
            (ProviderError::ModelUnavailable, MessageStatus::Failed),
        ] {
            assert_eq!(Failure::from(error).0, status);
        }
    }
}
