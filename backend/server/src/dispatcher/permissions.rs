//! Recheck revocation at the moment a selected step needs a provider.

use super::{logs, request::Request};
use crate::agents::Agents;
use airstrike_model::{
    AgentRole, Definition, Field, Grade, Observation, ObservationState, Verdict,
};
use airstrike_storage::{Result, Scope};
use tokio_util::sync::CancellationToken;

pub(crate) fn allowed(
    frozen: &Definition,
    current: &Definition,
    key: &str,
    role: AgentRole,
) -> bool {
    frozen
        .agents
        .iter()
        .find(|agent| agent.key == key && agent.role == role && !agent.disabled)
        .is_some_and(|accepted| {
            current.agents.iter().any(|agent| {
                agent.key == key
                    && agent.role == role
                    && agent.provider == accepted.provider
                    && !agent.disabled
            })
        })
}

impl Request<'_> {
    pub(super) async fn judge(
        &self,
        scope: &Scope,
        agents: &Agents,
        obs: &mut Observation,
        cancel: CancellationToken,
    ) -> Result<()> {
        if obs.state != ObservationState::Completed || cancel.is_cancelled() {
            return Ok(());
        }
        let definition = &self.plan.definition;
        let selected: Vec<_> = self
            .assignment
            .checks
            .iter()
            .filter(|check| check.step == self.step.key)
            .filter_map(|check| {
                definition
                    .behaviors
                    .iter()
                    .find(|behavior| behavior.key == check.behavior)
            })
            .filter(|behavior| behavior.check.field == Field::Grade)
            .collect();
        if selected.is_empty() {
            return Ok(());
        }
        let current = scope.detail().await?.definition;
        for behavior in &selected {
            let key = &behavior.check.judge;
            if !allowed(definition, &current, key, AgentRole::Judge) {
                let accepted = definition.agents.iter().find(|a| &a.key == key);
                obs.grades.push(Grade {
                    behavior: behavior.key.clone(),
                    agent: key.clone(),
                    model: accepted.map(|a| a.model.clone()).unwrap_or_default(),
                    effort: accepted.map(|a| a.effort.clone()).unwrap_or_default(),
                    verdict: Verdict::Blocked,
                    provisional: true,
                    reason: "Judge was disabled or its provider changed".into(),
                    ..Default::default()
                });
            }
        }
        if obs.grades.len() < selected.len() {
            logs::status(scope, self.work, "Evaluating selected semantic checks").await?;
            obs.grades = agents
                .judge(
                    self.plan,
                    self.assignment,
                    &self.step,
                    obs,
                    self.work.attempt_id,
                    cancel,
                )
                .await;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_model::{Agent, Provider};

    #[test]
    fn active_grants_follow_role_and_provider_while_run_settings_stay_pinned() {
        let mut frozen = Definition::default();
        frozen.agents.push(Agent {
            key: "judge".into(),
            role: AgentRole::Judge,
            ..Default::default()
        });
        let mut now = frozen.clone();
        let active = |def: &Definition| allowed(&frozen, def, "judge", AgentRole::Judge);
        now.agents[0].model = "future".into();
        assert!(active(&now));
        now.agents[0].disabled = true;
        assert!(!active(&now));
        now.agents[0].disabled = false;
        now.agents[0].provider = Provider::Opencode;
        assert!(!active(&now));
        assert!(!active(&Definition::default()));
    }
}
