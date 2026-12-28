//! Interrupt only the exact turn that was active when the request arrived.
//! PostgreSQL serializes starts. This registry owns in-process cancellation.

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

use airstrike_model::Access;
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

    fn close(&self) {
        let turns = self.turns.lock().unwrap();
        self.tasks.close();
        for token in turns.values() {
            token.cancel();
        }
    }
}

impl Agents {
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
        Ok(())
    }

    pub async fn shutdown(&self) {
        self.active.close();
        self.active.tasks.wait().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
