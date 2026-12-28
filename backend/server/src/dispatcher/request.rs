//! Build exactly the same request for dispatch and for read-only reconciliation.

use super::check_host;
use airstrike_core::{execution::Work, planner};
use airstrike_model::{Assignment, Host, Plan, Step, Task};
use airstrike_workers::{Invocation, Worker};
use std::collections::BTreeMap;
use uuid::Uuid;

pub(super) struct Request<'a> {
    pub plan: &'a Plan,
    pub work: &'a Work,
    pub assignment: &'a Assignment,
    pub step: Step,
    pub worker: &'a Worker,
    host: &'a Host,
}

impl<'a> Request<'a> {
    pub fn prepare(
        plan: &'a Plan,
        work: &'a Work,
        workers: &'a BTreeMap<String, Worker>,
        grants: &BTreeMap<String, Uuid>,
    ) -> Result<Self, String> {
        let worker = workers
            .get(&work.binding)
            .ok_or("Worker binding is unavailable")?;
        let host = plan
            .definition
            .hosts
            .iter()
            .find(|h| h.key == work.host)
            .ok_or("Missing accepted Host")?;
        check_host(plan.target_id, host, &worker.binding(&work.binding), grants)?;
        let assignment = plan
            .assignments
            .iter()
            .find(|a| a.key == work.assignment_key)
            .ok_or("Missing accepted assignment")?;
        let mut step = work.step.clone();
        step.task = planner::expand(&step.task, &assignment.config)?;
        Ok(Self {
            plan,
            work,
            assignment,
            step,
            worker,
            host,
        })
    }

    /// Probe at admission, even if the worker had a successful probe before.
    pub async fn verify(&self) -> Result<(), &'static str> {
        let probe = self
            .worker
            .probe()
            .await
            .map_err(|_| "Worker probe failed")?;
        if self.worker.profile().identity != probe.identity
            || (!self.host.platform.is_empty() && self.host.platform != probe.os)
            || (!self.host.architecture.is_empty() && self.host.architecture != probe.arch)
        {
            return Err("Probe does not match the accepted Host");
        }
        match &self.step.task {
            Task::Command { command } if !probe.commands.contains(command) => {
                Err("Required command unavailable on Host")
            }
            Task::Browser { .. } if !probe.browser => Err("Browser unavailable on Host"),
            _ => Ok(()),
        }
    }

    pub fn invocation(&self) -> Invocation {
        Invocation {
            target_id: self.plan.target_id,
            attempt_id: self.work.attempt_id,
            step_id: self.step.key.clone(),
            task: self.step.task.clone(),
            timeout_ms: self.step.timeout_ms.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_model::digest;
    use airstrike_workers::WorkerProfile;
    use tokio_util::sync::CancellationToken;

    #[tokio::test]
    async fn delivery_and_lookup_agree_without_mutating_frozen_inputs() {
        let root = tempfile::tempdir().unwrap();
        let worker = Worker::new(
            WorkerProfile {
                identity: "host".into(),
                ..Default::default()
            },
            root.path().to_owned(),
        )
        .unwrap();
        let workers = BTreeMap::from([("local".into(), worker)]);
        let mut plan = Plan {
            target_id: Uuid::now_v7(),
            ..Default::default()
        };
        plan.definition.hosts.push(Host {
            key: "test".into(),
            binding: "local".into(),
            test: true,
            ..Default::default()
        });
        plan.assignments.push(Assignment {
            key: "a".into(),
            config: BTreeMap::from([("language".into(), "fr".into())]),
            ..Default::default()
        });
        let work = Work {
            run_id: Uuid::now_v7(),
            job_id: Uuid::now_v7(),
            trial_id: Uuid::now_v7(),
            attempt_id: Uuid::now_v7(),
            assignment_key: "a".into(),
            host: "test".into(),
            binding: "local".into(),
            outputs: Default::default(),
            step: Step {
                key: "send".into(),
                task: Task::Echo {
                    text: "{{language}}".into(),
                    delay_ms: 0,
                },
                ..Default::default()
            },
        };
        let prepare = || Request::prepare(&plan, &work, &workers, &BTreeMap::new()).unwrap();
        let delivery = prepare();
        delivery.verify().await.unwrap();
        let frozen = digest(&work.step);
        let invocation = delivery.invocation();
        assert_eq!(
            invocation.task,
            Task::Echo {
                text: "fr".into(),
                delay_ms: 0
            }
        );
        assert_eq!(invocation.attempt_id, work.attempt_id);
        assert_eq!(digest(&invocation), digest(&prepare().invocation()));
        assert_eq!(frozen, digest(&work.step));
        assert!(prepare().lookup().await.is_none());
        let outcome = delivery
            .worker
            .invoke(invocation, CancellationToken::new(), None)
            .await;
        assert_eq!(outcome.stdout, "fr");
        assert_eq!(prepare().lookup().await, Some(outcome));
    }
}
