//! Quarantine release needs independent owner verification and a fresh check
//! against the original, still-enrolled resources. A live probe alone proves
//! neither that activity stopped nor that a workspace is clean.

use crate::dispatcher::check_host;
use airstrike_model::{Host, Incident, IncidentCommand, Job, Run};
use airstrike_storage::{Error, Result, Scope};
use airstrike_workers::Worker;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
use uuid::Uuid;

#[derive(Clone, Default)]
pub(super) struct Resources {
    pub workers: Arc<BTreeMap<String, Worker>>,
    pub grants: Arc<BTreeMap<String, Uuid>>,
}

pub(super) fn affected<'a>(incident: &Incident, run: &'a Run) -> Result<Option<&'a Job>> {
    if incident.target_id != run.target_id || incident.run_id != run.id {
        return Err(Error::NotFound);
    }
    incident
        .job_id
        .map(|id| {
            run.jobs
                .iter()
                .find(|job| job.id == id)
                .ok_or(Error::NotFound)
        })
        .transpose()
}

fn check_release(job: &Job, action: IncidentCommand) -> Result<bool> {
    if !job.status.terminal() {
        return Err(Error::Conflict(
            "Wait for the job to settle before making this decision.".into(),
        ));
    }
    if job.quarantined && action == IncidentCommand::Dismiss {
        return Err(Error::Conflict(
            "Quarantined work requires verified resolution.".into(),
        ));
    }
    Ok(job.quarantined)
}

impl Resources {
    pub async fn before_decision(
        &self,
        scope: &Scope,
        incident: &Incident,
        action: IncidentCommand,
    ) -> Result<Option<String>> {
        if !matches!(
            action,
            IncidentCommand::Resolve | IncidentCommand::Dismiss | IncidentCommand::Approve
        ) {
            return Ok(None);
        }
        let run = scope.run(incident.run_id).await?;
        let Some(job) = affected(incident, &run)? else {
            return Ok(None);
        };
        if !check_release(job, action)? {
            return Ok(None);
        }
        self.inspect(scope, &run, job).await.map(Some)
    }

    pub async fn inspect(&self, scope: &Scope, run: &Run, job: &Job) -> Result<String> {
        if scope.target_id() != run.target_id {
            return Err(Error::NotFound);
        }
        let hosts: BTreeSet<_> = [&job.host, &job.build_host]
            .into_iter()
            .filter(|key| !key.is_empty())
            .collect();
        if hosts.is_empty() {
            return Err(Error::Conflict(
                "No verified Host identity for this job.".into(),
            ));
        }
        let current = scope.detail().await?;
        let mut results = Vec::new();
        for key in hosts {
            let host = run
                .plan
                .definition
                .hosts
                .iter()
                .find(|h| h.key == *key)
                .filter(|h| current.definition.hosts.contains(h))
                .ok_or_else(|| {
                    Error::Conflict("The original Host has changed. Check its enrollment.".into())
                })?;
            scope.check_bindings(&run.plan.definition).await?;
            results.push(self.probe(run.target_id, host).await?);
        }
        Ok(results.join(" "))
    }

    async fn probe(&self, target: Uuid, host: &Host) -> Result<String> {
        let worker = self
            .workers
            .get(&host.binding)
            .ok_or_else(|| Error::Conflict("Original worker unavailable.".into()))?;
        check_host(target, host, &worker.binding(&host.binding), &self.grants)
            .map_err(Error::Conflict)?;
        let probe = worker.probe().await.map_err(|_| {
            Error::Conflict(
                "Could not verify the Host. Confirm connectivity and identity before release."
                    .into(),
            )
        })?;
        if probe.identity != worker.profile().identity
            || (!host.platform.is_empty() && probe.os != host.platform)
            || (!host.architecture.is_empty() && probe.arch != host.architecture)
        {
            return Err(Error::Conflict(
                "The Host no longer matches the accepted plan.".into(),
            ));
        }
        Ok(format!(
            "Verified Host {}. {} command bindings available. Browser {}.",
            host.key,
            probe.commands.len(),
            if probe.browser {
                "available"
            } else {
                "unavailable"
            }
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_model::State;
    use airstrike_workers::WorkerProfile;

    #[test]
    fn release_requires_the_exact_job_in_the_same_run_and_target() {
        let mut run = Run::default();
        run.jobs.push(Job::default());
        let mut incident = Incident {
            job_id: Some(run.jobs[0].id),
            ..Default::default()
        };
        assert!(affected(&incident, &run).unwrap().is_some());
        incident.job_id = Some(Uuid::now_v7());
        assert!(affected(&incident, &run).is_err());
        incident.job_id = None;
        assert!(affected(&incident, &run).unwrap().is_none());
        incident.run_id = Uuid::now_v7();
        assert!(affected(&incident, &run).is_err());
        run.id = incident.run_id;
        incident.target_id = Uuid::now_v7();
        assert!(affected(&incident, &run).is_err());
    }

    #[test]
    fn quarantine_cannot_be_dismissed_or_released_during_work() {
        let mut job = Job {
            status: State::Running,
            quarantined: true,
            ..Default::default()
        };
        assert!(check_release(&job, IncidentCommand::Resolve).is_err());
        job.status = State::Error;
        assert!(check_release(&job, IncidentCommand::Dismiss).is_err());
        assert!(check_release(&job, IncidentCommand::Resolve).unwrap());
        job.quarantined = false;
        assert!(!check_release(&job, IncidentCommand::Dismiss).unwrap());
    }

    #[tokio::test]
    async fn probes_check_grants_and_do_not_disclose_worker_identity() {
        let temp = tempfile::tempdir().unwrap();
        let target = Uuid::now_v7();
        let worker = Worker::new(
            WorkerProfile {
                identity: "private-identity".into(),
                ..Default::default()
            },
            temp.path().to_owned(),
        )
        .unwrap();
        let resources = Resources {
            workers: Arc::new(BTreeMap::from([("local".into(), worker)])),
            grants: Arc::new(BTreeMap::from([("local".into(), target)])),
        };
        let mut host = Host {
            key: "root".into(),
            binding: "local".into(),
            ..Default::default()
        };
        assert!(resources.probe(Uuid::now_v7(), &host).await.is_err());
        let response = resources.probe(target, &host).await.unwrap();
        assert!(response.contains("Verified Host root"));
        assert!(!response.contains("private-identity"));
        host.disabled = true;
        assert!(resources.probe(target, &host).await.is_err());
    }
}
