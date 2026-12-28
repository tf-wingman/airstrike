//! Bind isolated provider threads and interpret Agent replies.

use airstrike_core::programs::catalog;
use airstrike_model::{Agent, AgentRole, Provider};

mod author;
mod mode;
use mode::Mode;
mod trial;

/// Give each Target its own editable copies. A preferred model is a request
/// that must be verified by the configured provider at invocation time.
pub fn defaults() -> Vec<Agent> {
    let catalog = catalog();
    AgentRole::ALL
        .iter()
        .map(|&role| {
            let key = role.to_string();
            let entry = catalog
                .roles
                .iter()
                .find(|record| record.kind == "agent" && record.key == key)
                .expect("every Agent role has a release manifest");
            Agent {
                key,
                name: entry.name.clone(),
                role,
                provider: Provider::Codex,
                model: "gpt-6.1-sol".into(),
                effort: "high".into(),
                instructions: entry.content.clone(),
                disabled: false,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_target_starts_with_independent_role_preferences() {
        let mut agents = defaults();
        assert_eq!(agents.len(), 10);
        for (agent, role) in agents.iter().zip(AgentRole::ALL) {
            assert_eq!(agent.role, *role);
            assert_eq!(agent.key, role.to_string());
            assert_eq!((&*agent.model, &*agent.effort), ("gpt-6.1-sol", "high"));
            assert!(!agent.instructions.is_empty());
        }
        agents[0].instructions.clear();
        assert!(!defaults()[0].instructions.is_empty());
    }
}
