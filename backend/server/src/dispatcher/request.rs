//! Build exactly the same request for dispatch and for read-only reconciliation.

use super::check_host;
use airstrike_core::{execution::Work, planner};
use airstrike_model::{Assignment, Host, Labels, Plan, Step, Task};
use airstrike_workers::{Invocation, Worker, WorkerFile};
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
        let step = expand(worker, &work.step, &assignment.config, &work.outputs)?;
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

    pub fn invocation(&self, inputs: Vec<WorkerFile>) -> Invocation {
        Invocation {
            target_id: self.plan.target_id,
            attempt_id: self.work.attempt_id,
            step_id: self.step.key.clone(),
            task: self.step.task.clone(),
            timeout_ms: self.step.timeout_ms.into(),
            inputs,
        }
    }
}

/// Rebuild one request from frozen data for both dispatch and journal lookup.
/// A harmless value can form a credential when joined with a template, so
/// apply the worker redaction policy to both the inputs and the final fields.
fn expand(worker: &Worker, step: &Step, config: &Labels, outputs: &Labels) -> Result<Step, String> {
    let expanded = planner::expand_step(step, config, outputs)?;
    if outputs.is_empty() {
        return Ok(expanded);
    }
    let mut inputs: Vec<&str> = outputs.values().map(String::as_str).collect();
    match &expanded.task {
        Task::Http { body, .. } => inputs.push(body),
        Task::Agent { goal, .. } => inputs.push(goal),
        Task::Browser { steps, .. } => {
            for fill in steps.iter().filter(|op| op["data_only"] == true) {
                inputs.push(fill["value"].as_str().ok_or("Missing browser fill value")?);
            }
        }
        _ => return Err("Task does not accept prior outputs".into()),
    }
    if inputs.len() == outputs.len() || !worker.safe_inputs(&inputs) {
        return Err("Cannot forward sensitive or redacted step data".into());
    }
    Ok(expanded)
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_model::digest;
    use airstrike_workers::WorkerProfile;
    use serde_json::json;
    use tokio_util::sync::CancellationToken;

    #[test]
    fn prior_outputs_are_checked_before_and_after_rendering() {
        let root = tempfile::tempdir().unwrap();
        let worker = Worker::new(
            WorkerProfile {
                identity: "test".into(),
                redact: vec!["private-literal".into()],
                ..Default::default()
            },
            root.path().to_owned(),
        )
        .unwrap();
        let render = |task, value: &str| {
            let step = Step {
                key: "reply".into(),
                requires: vec!["ask".into()],
                task,
                ..Default::default()
            };
            let outputs = Labels::from([("ask".to_owned(), value.to_owned())]);
            expand(&worker, &step, &Labels::new(), &outputs).map(|s| s.task)
        };
        let http = Task::Http {
            url: "https://example.org/answer".into(),
            method: "POST".into(),
            body: json!({"message":"{{step:ask.stdout}}"}).to_string(),
        };
        let text = "hello \"there\" {{unexpanded}}";
        let Task::Http { body, .. } = render(http.clone(), text).unwrap() else {
            panic!()
        };
        assert_eq!(body, json!({"message":text}).to_string());
        for value in ["[ReDacted]", "Bearer example", "private-literal", ""] {
            assert!(render(http.clone(), value).is_err());
        }
        let goal = Task::Agent {
            agent: "driver".into(),
            goal: "Ask about private-{{step:ask.stdout}}".into(),
            rationale: "Adapt to the preceding reply".into(),
        };
        assert!(render(goal.clone(), "question").is_ok());
        assert!(render(goal, "literal").is_err());
        let browser = |value| Task::Browser {
            url: "https://example.org".into(),
            steps: vec![json!({"op":"fill", "selector":"#message",
                "value":value})],
            screenshot: false,
        };
        assert!(render(browser("{{step:ask.stdout}}"), "example").is_ok());
        assert!(render(browser("Bearer {{step:ask.stdout}}"), "example").is_err());
    }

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
            attachments: Vec::new(),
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
        let invocation = delivery.invocation(vec![]);
        assert_eq!(
            invocation.task,
            Task::Echo {
                text: "fr".into(),
                delay_ms: 0
            }
        );
        assert_eq!(invocation.attempt_id, work.attempt_id);
        assert_eq!(digest(&invocation), digest(&prepare().invocation(vec![])));
        assert_eq!(frozen, digest(&work.step));
        assert!(prepare().lookup(vec![]).await.is_none());
        let outcome = delivery
            .worker
            .invoke(invocation, CancellationToken::new(), None)
            .await;
        assert_eq!(outcome.stdout, "fr");
        assert_eq!(prepare().lookup(vec![]).await, Some(outcome));
    }
}
