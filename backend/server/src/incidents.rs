//! Apply scoped recovery decisions and keep the incident timeline.

mod advice;
mod consultation;
mod context;
mod decision;
mod diagnostics;
#[cfg(all(test, unix))]
mod integration;
mod resources;
mod review;
mod runtime;

use crate::agents::{Agents, sanitize};
use airstrike_model::{Incident, IncidentAction, IncidentCommand};
use airstrike_storage::{Command, Error, Result, Scope};
use airstrike_workers::Worker;
use chrono::Utc;
use context::Context;
use resources::Resources;
use std::{collections::BTreeMap, sync::Arc};
use tokio_util::{sync::CancellationToken, task::TaskTracker};
use uuid::Uuid;

#[derive(Clone)]
pub struct Incidents {
    agents: Agents,
    resources: Resources,
    stop: CancellationToken,
    tasks: TaskTracker,
}

impl Incidents {
    pub fn new(agents: Agents, workers: Arc<BTreeMap<String, Worker>>) -> Self {
        Self {
            agents,
            resources: Resources {
                workers,
                ..Default::default()
            },
            stop: CancellationToken::new(),
            tasks: TaskTracker::new(),
        }
    }

    pub fn with_grants(mut self, grants: Arc<BTreeMap<String, Uuid>>) -> Self {
        self.resources.grants = grants;
        self
    }

    /// The acknowledgement is the durable action. Agent findings arrive as a
    /// separate Target event and stay in the incident timeline.
    pub async fn apply(
        &self,
        scope: Scope,
        actor: &str,
        id: Uuid,
        cmd: &Command,
        mut input: IncidentAction,
    ) -> Result<Incident> {
        let _admission = self.tasks.token();
        if self.stop.is_cancelled() {
            return Err(Error::Conflict("Incident service is stopping.".into()));
        }
        let target = scope.authorize(decision::minimum(input.command)).await?;
        if target.archived {
            return Err(Error::Conflict("Target is archived.".into()));
        }
        let incident = scope.incident(id).await?;
        if let Err(error) = decision::validate(&incident, &input, target.access) {
            // A duplicate command still has the original revision. Let the
            // transaction replay its response before reporting a conflict.
            return scope.update_incident(id, cmd, |_| Err(error)).await;
        }
        input.note = sanitize(&input.note);
        if input.command == IncidentCommand::Propose && input.note.contains("[redacted]") {
            return Err(Error::Invalid(
                "Remove sensitive values from the proposal.".into(),
            ));
        }
        let user = format!("{} ({})", sanitize(actor), scope.actor_id());
        let verification = self
            .resources
            .before_decision(&scope, &incident, input.command)
            .await?;
        let context = Context::prepare(&scope, &incident, &input, target.revision).await?;
        let mut fresh = false;
        let accepted = scope
            .update_incident_at(id, cmd, target.revision, |current| {
                let now = Utc::now();
                decision::record(current, &user, &input, target.access, now, target.revision)?;
                if let Some(context) = &context {
                    context.ticket.reserve(current, now)?;
                }
                if let Some(note) = &verification {
                    decision::append(current, "AirStrike", IncidentCommand::Note, note, now)
                        .target_revision = target.revision;
                }
                fresh = true;
                Ok(())
            })
            .await?;
        if fresh && let Some(context) = context {
            let agents = self.agents.clone();
            let resources = self.resources.clone();
            let cancel = self.stop.child_token();
            let request = accepted.clone();
            self.tasks.spawn(async move {
                if let Err(error) = context.complete(scope, request, agents, resources, cancel).await {
                    tracing::warn!(incident = %id, %error, "Unable to record incident consultation");
                }
            });
        }
        Ok(accepted)
    }

    pub async fn shutdown(&self) {
        self.stop.cancel();
        self.tasks.close();
        self.tasks.wait().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn shutdown_cancels_all_shared_work_before_returning() {
        let service = Incidents::new(
            Agents::new(Default::default(), Default::default()),
            Arc::default(),
        );
        let child = service.stop.child_token();
        let work = service.tasks.spawn(child.cancelled_owned());
        service.clone().shutdown().await;
        assert!(service.stop.is_cancelled());
        assert!(service.tasks.is_empty());
        work.await.unwrap();
    }
}
