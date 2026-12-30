//! One opt-in improvement. The wait survives a restart. A provider turn or
//! a launch with an uncertain outcome is never automatically submitted again.

use airstrike_model::{Message, MessageStatus, Run, SendMessage, State};
use airstrike_storage::{Iteration, Scope};
use tokio::time::{self, Duration};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{
    Pending,
    effects::{Staged, check_stop},
    outcome::Completion,
    provider::Failure,
};
use crate::{
    agents::{Agents, Mode},
    dispatcher::Dispatcher,
};

mod brief;
mod gate;
mod grants;
mod recovery;

type Result<T> = std::result::Result<T, Failure>;

/// Interrupt cancels the local ticket and invalidates the durable wait.
/// Either write may win a race with reading or claiming that wait.
fn live_checkpoint(checkpoint: Option<Iteration>, cancel: &CancellationToken) -> Result<Iteration> {
    check_stop(cancel)?;
    checkpoint.ok_or_else(|| Failure::failed("The iteration is no longer waiting."))
}

impl Agents {
    /// Both live and restored turns start from the committed run checkpoint.
    /// The first launch may have advanced the working revision itself.
    pub(super) async fn continue_iteration(
        &self,
        message: Message,
        scope: &Scope,
        dispatcher: &Dispatcher,
        cancel: &CancellationToken,
    ) -> Result<()> {
        if message.target_id != scope.target_id()
            || message.actor != scope.actor_id()
            || message.status != MessageStatus::Running
        {
            return Err(airstrike_storage::Error::Forbidden.into());
        }
        let waiting = scope.waiting_iteration(message.id).await?;
        if self.active.stopping() {
            return Ok(());
        }
        let checkpoint = live_checkpoint(waiting, cancel)?;
        let input = SendMessage {
            agent: message.agent.clone(),
            content: message.content.clone(),
            ..Default::default()
        };
        let mut request = Pending::new(message.actor, scope.detail().await?, input)?;
        request.message = message;
        if request.mode != Mode::Iterate
            || request.detail.target.revision != checkpoint.target_revision
            || request.iteration_grants(self)? != checkpoint.grant_digest
        {
            return Err(Failure::failed(
                "The Target or its grants changed. Iteration stopped.",
            ));
        }

        let Some(state) = request
            .wait_for_run(self, scope, &checkpoint, cancel)
            .await?
        else {
            return Ok(());
        };
        let id = checkpoint.run_id;
        if state != State::Finished {
            check_stop(cancel)?;
            return request.end_iteration(scope, id, None).await;
        }
        let run = scope.run(id).await?;
        let (run, reviewable) = tokio::task::spawn_blocking(move || {
            let reviewable = gate::reviewable(&run);
            (run, reviewable)
        })
        .await
        .map_err(|_| Failure::failed("Could not verify the first run."))?;
        if !reviewable {
            check_stop(cancel)?;
            return request.end_iteration(scope, id, None).await;
        }
        scope.check_bindings(&request.detail.definition).await?;
        if self.active.stopping() {
            return Ok(());
        }
        check_stop(cancel)?;
        // From this claim onward, an interrupted service may have submitted
        // the review. Restart reconciliation must preserve that uncertainty.
        let claimed = scope.claim_iteration(request.message.id).await?;
        if live_checkpoint(claimed, cancel)? != checkpoint {
            return Err(Failure::failed("The iteration changed before review."));
        }
        let completion = request.propose(self, scope, cancel, Some(&run)).await?;
        request.authorized(scope).await?;
        let agents = self.clone();
        let (request, review) = tokio::task::spawn_blocking(move || {
            let stage = request.follow_up(&agents, &run, completion);
            (request, stage)
        })
        .await
        .map_err(|_| Failure::failed("Could not validate the follow-up plan."))?;
        check_stop(cancel)?;
        let next = if let Some((effects, next)) = review? {
            effects.apply(&request, scope, dispatcher, cancel).await?;
            Some(next)
        } else {
            None
        };
        request.end_iteration(scope, id, next).await
    }
}

impl Pending {
    async fn wait_for_run(
        &self,
        agents: &Agents,
        scope: &Scope,
        checkpoint: &Iteration,
        cancel: &CancellationToken,
    ) -> Result<Option<State>> {
        let mut poll = time::interval(Duration::from_millis(500));
        poll.set_missed_tick_behavior(time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                biased;
                _ = cancel.cancelled() => {
                    if agents.active.stopping() { return Ok(None); }
                    return Err(airstrike_providers::Error::Interrupted.into());
                }
                _ = poll.tick() => {
                    self.authorized(scope).await?;
                    let state = scope.run_status(checkpoint.run_id).await?;
                    if !matches!(state, State::Queued | State::Running) {
                        return Ok(Some(state));
                    }
                }
            }
        }
    }

    fn follow_up(
        &self,
        agents: &Agents,
        first: &Run,
        completion: Completion,
    ) -> Result<Option<(Staged, Uuid)>> {
        if completion.changes.is_none() || completion.launch.is_none() {
            return Ok(None);
        }
        let mut staged = self.stage(agents, completion)?;
        let Some(next) = &mut staged.run else {
            return Ok(None);
        };
        next.parent_run_id = Some(first.id);
        if gate::improvement(first, next).is_err() {
            return Ok(None);
        }
        let id = next.id;
        Ok(Some((staged, id)))
    }

    /// Only server-generated launch receipts go to chat. Product evidence
    /// remains in the two linked runs until a user requests a report.
    async fn end_iteration(&self, scope: &Scope, first: Uuid, next: Option<Uuid>) -> Result<()> {
        let receipt = match next {
            Some(id) => format!("Started run {first} and follow-up run {id}."),
            None => format!("Started run {first}. No follow-up launched."),
        };
        let reply = self.reply(
            receipt,
            self.message.model.clone(),
            self.message.effort.clone(),
        );
        self.finish(scope, &reply).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interrupt_takes_precedence_over_a_concurrently_canceled_checkpoint() {
        let cancel = CancellationToken::new();
        assert_eq!(
            live_checkpoint(None, &cancel).unwrap_err().0,
            MessageStatus::Failed
        );
        cancel.cancel();
        let checkpoint = Iteration {
            message_id: Uuid::now_v7(),
            run_id: Uuid::now_v7(),
            grant_digest: "grant".into(),
            target_revision: 2,
        };
        for value in [None, Some(checkpoint)] {
            assert_eq!(
                live_checkpoint(value, &cancel).unwrap_err().0,
                MessageStatus::Interrupted
            );
        }
    }
}
