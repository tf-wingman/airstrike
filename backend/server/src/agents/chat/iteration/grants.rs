use airstrike_model::digest;
use airstrike_providers::Connection;
use airstrike_storage::{Error, Result};

use super::super::Pending;
use crate::agents::Agents;

impl Pending {
    /// Reuse the exact authority that launched the first run. The provider
    /// separately verifies its account binding when resuming the thread.
    pub(in crate::agents::chat) fn iteration_grants(&self, agents: &Agents) -> Result<String> {
        let target = &self.detail.target;
        let binding = agents
            .connection(target.id, self.agent.provider)
            .map_err(|e| Error::Conflict(e.to_string()))?;
        let connection = match binding {
            Connection::Codex { binary, state_dir } => digest(&(
                "codex",
                binary.to_string_lossy(),
                state_dir.to_string_lossy(),
            )),
            Connection::CodexWithLogin {
                binary,
                state_dir,
                login_home,
            } => digest(&(
                "codex-with-login",
                binary.to_string_lossy(),
                state_dir.to_string_lossy(),
                login_home.to_string_lossy(),
            )),
            Connection::OpenCode { endpoint, .. } => digest(&("opencode", endpoint)),
        };
        let bindings = agents.capabilities(&self.detail).map_err(Error::Conflict)?;
        let owners: Vec<_> = bindings
            .values()
            .map(|b| agents.grants.get(&b.key))
            .collect();
        Ok(digest(&(
            "airstrike.iteration.v1",
            target.id,
            target.access,
            self.message.actor,
            &self.agent,
            connection,
            agents.sources.contains(target.id),
            bindings,
            owners,
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_model::{Access, AgentRole, Binding, Host, Provider, SendMessage, TargetDetail};
    use std::collections::BTreeMap;
    use uuid::Uuid;

    #[test]
    fn restart_grants_include_the_actor_and_worker_capabilities() {
        let mut detail = TargetDetail::default();
        let target = Uuid::now_v7();
        detail.target.id = target;
        detail.target.access = Access::Owner;
        detail.definition.agents = crate::agents::defaults();
        detail.definition.hosts.push(Host {
            key: "test".into(),
            binding: "fixture".into(),
            test: true,
            ..Default::default()
        });
        let mut request = Pending::new(
            Uuid::now_v7(),
            detail,
            SendMessage {
                agent: AgentRole::Coordinator.to_string(),
                content: "/run readiness".into(),
                ..Default::default()
            },
        )
        .unwrap();
        let service = |commands| {
            let connection = Connection::Codex {
                binary: "/bin/codex".into(),
                state_dir: "/example".into(),
            };
            let binding = Binding {
                key: "fixture".into(),
                commands,
                enabled: true,
                ..Default::default()
            };
            Agents::new(
                BTreeMap::from([((target, Provider::Codex), connection)]),
                Default::default(),
            )
            .with_bindings(
                BTreeMap::from([("fixture".into(), binding)]).into(),
                Default::default(),
            )
        };
        let original = service(vec!["ready".into()]);
        let digest = request.iteration_grants(&original).unwrap();
        assert_ne!(request.iteration_grants(&service(vec![])).unwrap(), digest);
        request.detail.target.revision += 1;
        assert_eq!(request.iteration_grants(&original).unwrap(), digest);
        request.message.actor = Uuid::now_v7();
        assert_ne!(request.iteration_grants(&original).unwrap(), digest);
    }
}
