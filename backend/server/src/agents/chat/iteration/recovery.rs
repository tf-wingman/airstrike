//! Reattach only waits whose original actor is still configured. A Target
//! owner running startup reconciliation cannot impersonate that actor.

use airstrike_model::{MessageRole, MessageStatus};
use airstrike_storage::{Error, Result, Scope, Store};

use crate::{
    agents::{Agents, chat::queue::record_failure},
    auth::Auth,
    dispatcher::Dispatcher,
};

impl Agents {
    /// Call under the installation lock before settling orphaned messages.
    /// A missing or consumed checkpoint is never permission to ask again.
    pub(crate) async fn resume_iterations(
        &self,
        scope: &Scope,
        store: &Store,
        auth: &Auth,
        dispatcher: &Dispatcher,
    ) -> Result<()> {
        for message in scope.active_messages().await? {
            if message.status != MessageStatus::Running
                || message.role != MessageRole::User
                || self.active.get(message.id).is_some()
                || !auth.principals().any(|user| user.id == message.actor)
            {
                continue;
            }
            let actor = store.scope(message.actor, scope.target_id());
            match actor.waiting_iteration(message.id).await {
                Ok(Some(_)) => {}
                Ok(None) | Err(Error::NotFound | Error::Forbidden) => continue,
                Err(error) => return Err(error),
            }
            let id = message.id;
            let ticket = self.active.enter(id)?;
            let service = self.clone();
            let dispatcher = dispatcher.clone();
            tokio::spawn(async move {
                if let Err(error) = service
                    .continue_iteration(message, &actor, &dispatcher, &ticket.cancel)
                    .await
                {
                    record_failure(&actor, id, error).await;
                }
            });
        }
        Ok(())
    }
}
