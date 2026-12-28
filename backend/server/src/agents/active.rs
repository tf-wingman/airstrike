//! Interrupt only the exact turn that was active when the request arrived.
//! PostgreSQL serializes starts. This registry owns in-process cancellation.

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

use airstrike_model::{Access, Message, MessageStatus};
use airstrike_storage::{Error, Result, Scope};
use tokio_util::{
    sync::CancellationToken,
    task::{TaskTracker, task_tracker::TaskTrackerToken},
};
use uuid::Uuid;

use super::Agents;

#[derive(Default)]
pub(super) struct Registry {
    tasks: TaskTracker,
    turns: Mutex<BTreeMap<Uuid, CancellationToken>>,
}

pub(super) struct Ticket {
    registry: Arc<Registry>,
    _task: TaskTrackerToken,
    id: Uuid,
    pub(super) cancel: CancellationToken,
}

impl Drop for Ticket {
    fn drop(&mut self) {
        self.registry.turns.lock().unwrap().remove(&self.id);
    }
}

impl Registry {
    pub(super) fn enter(self: &Arc<Self>, id: Uuid) -> Result<Ticket> {
        let mut turns = self.turns.lock().unwrap();
        if self.tasks.is_closed() {
            return Err(Error::Conflict("The Agent service is stopping.".into()));
        }
        if turns.contains_key(&id) {
            return Err(Error::Conflict("This turn is already running.".into()));
        }
        let cancel = CancellationToken::new();
        turns.insert(id, cancel.clone());
        Ok(Ticket {
            registry: self.clone(),
            id,
            cancel,
            _task: self.tasks.token(),
        })
    }

    pub(super) fn get(&self, id: Uuid) -> Option<CancellationToken> {
        self.turns.lock().unwrap().get(&id).cloned()
    }

    pub(super) fn stopping(&self) -> bool {
        self.tasks.is_closed()
    }

    fn close(&self) {
        let turns = self.turns.lock().unwrap();
        self.tasks.close();
        for token in turns.values() {
            token.cancel();
        }
    }
}

impl Agents {
    /// A single service holds the installation lock. A durable active row
    /// without a live ticket belongs to a previous owner. Never submit it
    /// again, even when the provider's final answer cannot be recovered.
    pub async fn recover(&self, scope: &Scope) -> Result<()> {
        for message in scope.active_messages().await? {
            if self.active.get(message.id).is_none() {
                scope
                    .update_message(message.id, |current| {
                        reconcile(current);
                        Ok(())
                    })
                    .await?;
            }
        }
        Ok(())
    }

    /// An acknowledgement requests cancellation. The provider's terminal
    /// status determines whether that interruption was confirmed.
    pub async fn interrupt(&self, scope: &Scope, agent: &str) -> Result<()> {
        let target = scope.authorize(Access::Operator).await?;
        let turn = scope
            .active_messages()
            .await?
            .into_iter()
            .find(|entry| entry.agent == agent)
            .ok_or_else(|| Error::Conflict("This Agent has no active turn.".into()))?;
        if turn.actor != scope.actor_id() && target.access != Access::Owner {
            return Err(Error::Forbidden);
        }
        let cancel = self
            .active
            .get(turn.id)
            .ok_or_else(|| Error::Conflict("No active local provider for this turn.".into()))?;
        cancel.cancel();
        if turn.content.split_whitespace().next() == Some("/iterate") {
            scope.interrupt_iteration(turn.id).await?;
        }
        Ok(())
    }

    pub async fn shutdown(&self) {
        self.active.close();
        self.active.tasks.wait().await;
    }
}

fn reconcile(message: &mut Message) {
    match message.status {
        MessageStatus::Queued => {
            message.status = MessageStatus::Interrupted;
            message.error = "The service stopped before submitting this turn.".into();
        }
        MessageStatus::Running => {
            message.status = MessageStatus::Uncertain;
            message.error = "The service lost contact during this turn. Check the provider and Target history before retrying.".into();
        }
        // The request could have completed after reading the active list.
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restart_distinguishes_unsent_from_potentially_accepted_requests() {
        use MessageStatus::*;
        for (before, after) in [
            (Queued, Interrupted),
            (Running, Uncertain),
            (Completed, Completed),
        ] {
            let mut turn = Message {
                status: before,
                ..Default::default()
            };
            reconcile(&mut turn);
            assert_eq!(turn.status, after);
            assert_eq!(turn.error.is_empty(), before == Completed);
            let once = turn.clone();
            reconcile(&mut turn);
            assert_eq!(turn, once);
        }
    }

    #[tokio::test]
    async fn stale_interrupt_cannot_stop_a_successor_and_shutdown_drains_tickets() {
        let registry = Arc::new(Registry::default());
        let first = Uuid::now_v7();
        let request = registry.enter(first).unwrap();
        assert!(registry.enter(first).is_err());
        let interrupt = registry.get(first).unwrap();
        drop(request);
        assert!(registry.get(first).is_none());
        let next = registry.enter(Uuid::now_v7()).unwrap();
        interrupt.cancel();
        assert!(!next.cancel.is_cancelled());
        registry.close();
        assert!(next.cancel.is_cancelled());
        assert!(registry.enter(Uuid::now_v7()).is_err());
        assert!(!registry.tasks.is_empty());
        drop(next);
        registry.tasks.wait().await;
    }
}
