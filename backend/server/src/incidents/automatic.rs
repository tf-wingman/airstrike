//! Only an installation grant can opt a Target into automatic escalation.
//! A held resource or exhausted retries can justify a Solver. A failed check
//! is ordinary product evidence and never enough by itself.

use super::{Incidents, advice};
use airstrike_model::{
    AgentRole, Incident, IncidentAction, IncidentCommand, IncidentStatus, Job, State, digest,
};
use airstrike_storage::{Command, Result, Scope, Store};
use std::{collections::BTreeSet, sync::Arc};
use uuid::Uuid;

pub(super) struct Settings {
    store: Store,
    targets: BTreeSet<Uuid>,
}

fn eligible(job: &Job) -> bool {
    job.status.terminal()
        && (job.quarantined
            || (matches!(job.status, State::Blocked | State::Error)
                && job.trials.iter().any(|trial| {
                    trial.attempts.len() > 1
                        && trial
                            .attempts
                            .last()
                            .is_some_and(|a| a.status == State::Error)
                })))
}

impl Incidents {
    pub fn with_auto_investigation(
        mut self,
        store: Store,
        targets: impl IntoIterator<Item = Uuid>,
    ) -> Self {
        self.automatic = Some(Arc::new(Settings {
            store,
            targets: targets.into_iter().collect(),
        }));
        self
    }

    /// Called only for a newly recorded incident. Never let a provider
    /// request keep the dispatch lease alive or delay unrelated work.
    pub fn on_exhaustion(&self, scope: &Scope, incident: &Incident, job: &Job) {
        let Some(settings) = &self.automatic else {
            return;
        };
        let _admission = self.tasks.token();
        if self.stop.is_cancelled()
            || scope.target_id() != incident.target_id
            || !settings.targets.contains(&incident.target_id)
            || incident.status != IncidentStatus::Open
            || incident.revision != 1
            || incident.job_id != Some(job.id)
            || !eligible(job)
        {
            return;
        }
        let actor = settings.store.scope(scope.actor_id(), scope.target_id());
        // Coalesce a burst with the same failure class on the same Hosts
        // in one run. Each job still retains its own incident and evidence.
        let group = digest(&(&job.host, &job.build_host, job.quarantined, job.status));
        let run = incident.run_id;
        let id = incident.id;
        let service = self.clone();
        self.tasks.spawn(async move {
            if let Err(error) = service.investigate(actor, run, id, &group).await {
                tracing::warn!(incident = %id, %error, "Automatic investigation did not start");
            }
        });
    }

    async fn investigate(&self, scope: Scope, run: Uuid, id: Uuid, group: &str) -> Result<()> {
        let command = Command::new(format!("incident/exhaustion/{group}"), run, group)?;
        if scope.lookup::<Incident>(&command).await?.is_some() {
            return Ok(());
        }
        let detail = scope.detail().await?;
        if advice::select(&detail.definition, AgentRole::Solver).is_err() {
            return Ok(());
        }
        let input = IncidentAction {
            revision: 1,
            command: IncidentCommand::Investigate,
            note: "Automatic investigation after deterministic recovery stopped. Check the blocker and propose the next safe verification.".into(),
        };
        self.apply(scope, "Executor", id, &command, input).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_model::{Attempt, Trial};

    #[test]
    fn ordinary_product_verdicts_and_transient_errors_stay_deterministic() {
        let attempt = Attempt {
            status: State::Error,
            ..Default::default()
        };
        let mut job = Job {
            status: State::Error,
            trials: vec![Trial {
                attempts: vec![attempt.clone()],
                ..Default::default()
            }],
            ..Default::default()
        };
        assert!(!eligible(&job));
        job.trials[0].attempts.push(attempt);
        assert!(eligible(&job));
        job.status = State::Finished;
        assert!(!eligible(&job));
        job.status = State::Aborted;
        job.quarantined = true;
        assert!(eligible(&job));
        job.status = State::Running;
        assert!(!eligible(&job));
    }
}
