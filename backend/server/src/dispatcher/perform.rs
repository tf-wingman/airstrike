//! Revalidate the committed intent and current capabilities at the point of use.

use super::{Runtime, agent_allowed, logs, receipt, request::Request};
use airstrike_core::execution::Work;
use airstrike_model::{AgentRole, Observation, Plan, Task};
use airstrike_storage::{Error, Result, Scope};
use airstrike_workers::Outcome;
use tokio_util::sync::CancellationToken;

impl Runtime {
    pub(super) async fn perform(
        &self,
        scope: &Scope,
        plan: &Plan,
        work: &Work,
        cancel: CancellationToken,
    ) -> Result<Observation> {
        if scope.target_id() != plan.target_id {
            return Err(Error::Forbidden);
        }
        let skipped = |outcome| receipt::unpack(&work.step.key, outcome).0;
        let request = match Request::prepare(plan, work, &self.workers, &self.grants) {
            Ok(request) => request,
            Err(reason) => return Ok(skipped(Outcome::blocked(&reason))),
        };
        match scope.check_bindings(&plan.definition).await {
            Err(Error::Invalid(_) | Error::Conflict(_)) => {
                return Ok(skipped(Outcome::blocked("Host enrollment changed")));
            }
            result => result?,
        }
        logs::status(scope, work, format!("Checking Host {}", work.host)).await?;
        if let Err(reason) = request.verify().await {
            return Ok(skipped(Outcome::blocked(reason)));
        }
        if let Task::Agent { agent, .. } = &request.step.task
            && !agent_allowed(
                &plan.definition,
                &scope.detail().await?.definition,
                agent,
                AgentRole::TestDriver,
            )
        {
            return Ok(skipped(Outcome::blocked("Test Driver grant unavailable")));
        }
        let inputs = match request.inputs(scope, &self.artifacts).await {
            Ok(inputs) => inputs,
            Err(reason) => return Ok(skipped(Outcome::blocked(reason))),
        };
        // Probes and attachment verification can take time. Recheck
        // the job and lease together immediately before the side effect.
        logs::status(scope, work, format!("Dispatching step {}", work.step.key)).await?;
        if !scope
            .dispatchable(work.run_id, work.job_id, work.attempt_id)
            .await?
            || cancel.is_cancelled()
        {
            return Ok(skipped(Outcome::aborted("Dispatch cancelled")));
        }
        let mut obs = if matches!(request.step.task, Task::Agent { .. }) {
            self.agents
                .drive_leased(
                    plan,
                    request.assignment,
                    &request.step,
                    work,
                    cancel.clone(),
                )
                .await
        } else {
            request
                .invoke_worker(scope, &self.artifacts, inputs, cancel.clone())
                .await
        };
        receipt::process(&plan.definition, &request.step, &mut obs);
        request.judge(scope, &self.agents, &mut obs, cancel).await?;
        Ok(obs)
    }
}
