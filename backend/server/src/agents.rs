//! Bind isolated provider threads and interpret Agent replies.

use std::{collections::BTreeMap, sync::Arc};

use airstrike_core::programs::catalog;
use airstrike_model::{Agent, AgentRole, Binding, Provider, ProviderCatalog, ProviderModel};
use airstrike_providers::{Connection, Error as ProviderError};
pub use airstrike_workers::sanitize_text as sanitize;
use uuid::Uuid;

mod active;
mod approval;
mod author;
mod bindings;
mod chat;
#[cfg(all(test, unix))]
pub(crate) mod integration;
mod isolated;
mod mode;
mod object;
mod trial;

use crate::discovery::Sources;
use mode::Mode;

/// A connection is an operator grant for one Target and one provider.
/// Agent keys, source locators and model names cannot add a connection.
#[derive(Clone)]
pub struct Agents {
    connections: Arc<BTreeMap<(Uuid, Provider), Connection>>,
    sources: Sources,
    active: Arc<active::Registry>,
    bindings: Arc<BTreeMap<String, Binding>>,
    grants: Arc<BTreeMap<String, Uuid>>,
}

impl Agents {
    pub fn new(connections: BTreeMap<(Uuid, Provider), Connection>, sources: Sources) -> Self {
        Self {
            connections: Arc::new(connections),
            sources,
            active: Arc::default(),
            bindings: Arc::default(),
            grants: Arc::default(),
        }
    }

    fn connection(&self, target: Uuid, provider: Provider) -> Result<&Connection, ProviderError> {
        match (provider, self.connections.get(&(target, provider))) {
            (Provider::Codex, Some(c @ Connection::Codex { .. }))
            | (Provider::Opencode, Some(c @ Connection::OpenCode { .. }))
                if !target.is_nil() =>
            {
                Ok(c)
            }
            _ => Err(ProviderError::Configuration),
        }
    }

    /// Include unavailable providers so a missing requested model remains
    /// distinguishable from an absent connection.
    pub async fn models(&self, target: Uuid) -> Vec<ProviderCatalog> {
        futures::future::join_all(Provider::ALL.iter().map(|&provider| async move {
            let mut result = ProviderCatalog {
                provider,
                ..Default::default()
            };
            let Ok(connection) = self.connection(target, provider) else {
                result.message =
                    "The operator has not connected this provider for this Target.".into();
                return result;
            };
            match connection.discover().await {
                Ok(catalog) => {
                    result.version = catalog.version;
                    result.available = true;
                    result.models = catalog
                        .models
                        .into_iter()
                        .map(|m| ProviderModel {
                            id: m.id,
                            name: m.name,
                            efforts: m.efforts,
                            default_effort: m.default_effort,
                        })
                        .collect();
                }
                Err(error) => result.message = error.to_string(),
            }
            result
        }))
        .await
    }
}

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

    #[tokio::test]
    async fn discovery_requires_the_requested_provider_on_the_exact_target() {
        let target = Uuid::now_v7();
        let connection = Connection::OpenCode {
            endpoint: String::new(),
            password: None,
        };
        let service = Agents::new(
            BTreeMap::from([
                ((target, Provider::Codex), connection.clone()),
                ((target, Provider::Opencode), connection),
            ]),
            Sources::default(),
        );
        assert!(service.connection(target, Provider::Codex).is_err());
        assert!(service.connection(target, Provider::Opencode).is_ok());
        let catalogs = service.models(Uuid::now_v7()).await;
        assert_eq!(catalogs.len(), Provider::ALL.len());
        assert!(
            catalogs
                .iter()
                .all(|c| !c.available && !c.message.is_empty() && c.models.is_empty())
        );
    }
}
