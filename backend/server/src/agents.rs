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
            | (Provider::Codex, Some(c @ Connection::CodexWithLogin { .. }))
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
                Ok(catalog) => result = public_catalog(provider, catalog),
                Err(ProviderError::Authentication)
                    if matches!(connection, Connection::CodexWithLogin { .. }) =>
                {
                    result.message =
                        "Sign in to the local Codex account authorized for this Target.".into();
                }
                Err(error) => result.message = error.to_string(),
            }
            result
        }))
        .await
    }
}

/// Native names are used verbatim when selecting a model. Omit unsafe
/// records so the client can only select unchanged identifiers.
fn public_catalog(provider: Provider, catalog: airstrike_providers::Catalog) -> ProviderCatalog {
    let mut result = ProviderCatalog {
        provider,
        available: true,
        ..Default::default()
    };
    if isolated::safe_metadata(&catalog.version) {
        result.version = catalog.version;
    } else {
        result.message = "Invalid provider version omitted.".into();
    }
    for model in catalog.models {
        if isolated::verify_settings(&model.id, model.default_effort.as_deref()).is_err()
            || !isolated::safe_metadata(&model.name)
            || model.efforts.iter().any(|id| !isolated::safe_metadata(id))
        {
            result.message = "Invalid provider metadata omitted.".into();
            continue;
        }
        result.models.push(ProviderModel {
            id: model.id,
            name: model.name,
            efforts: model.efforts,
            default_effort: model.default_effort,
        });
    }
    result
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

    #[test]
    fn model_discovery_never_publishes_credential_values_or_control_sequences() {
        use airstrike_providers::{Catalog, Model};
        let good = Model {
            id: "company/assistant".into(),
            name: "Assistant".into(),
            efforts: vec!["high".into()],
            default_effort: Some("high".into()),
        };
        let mut models = vec![good.clone()];
        for corrupt in [
            |m: &mut Model| m.id = "private\nvalue".into(),
            |m: &mut Model| m.name = "Bearer private".into(),
            |m: &mut Model| m.efforts.push("private\r".into()),
            |m: &mut Model| m.default_effort = Some("password=private".into()),
        ] {
            let mut bad = good.clone();
            corrupt(&mut bad);
            models.push(bad);
        }
        let result = public_catalog(
            Provider::Opencode,
            Catalog {
                version: "2.6.7\nprivate".into(),
                models,
            },
        );
        assert!(result.available && !result.message.is_empty());
        assert_eq!(result.models.len(), 1);
        assert_eq!(result.models[0].id, good.id);
        assert!(!serde_json::to_string(&result).unwrap().contains("private"));
    }
}
