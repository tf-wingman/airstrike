//! Compose the deterministic and Agent Programs with the same Target grants.

use crate::{
    agents::Agents,
    artifacts::ArtifactStore,
    auth::Auth,
    config::{Config, private_directory},
    dispatcher::Dispatcher,
    incidents::Incidents,
    registry::Registry,
};
use airstrike_storage::{Actor, Error, Result as StorageResult, Store};
use anyhow::Result;
use std::sync::Arc;
use tokio::sync::Semaphore;

#[derive(Clone)]
pub struct Service {
    pub auth: Arc<Auth>,
    pub store: Store,
    pub registry: Registry,
    pub artifacts: ArtifactStore,
    pub agents: Agents,
    pub incidents: Incidents,
    pub dispatcher: Dispatcher,
    planning: Arc<Semaphore>,
}

impl Service {
    pub async fn connect(config: &Config, database: &str) -> Result<Self> {
        private_directory(&config.data_dir)?;
        let auth = Arc::new(Auth::new(&config.principals)?);
        let registry = Registry::new(config)?;
        let artifacts = ArtifactStore::new(config.data_dir.join("objects"))?;
        let agents = config.agents(&registry)?;
        let store = Store::connect(database)
            .await?
            .with_bindings(registry.identities());
        let incidents = Incidents::new(agents.clone(), registry.workers.clone())
            .with_grants(registry.grants.clone())
            .with_auto_investigation(
                store.clone(),
                config
                    .targets
                    .iter()
                    .filter(|t| t.auto_investigate)
                    .map(|t| t.id),
            );
        let dispatcher =
            Dispatcher::new(registry.workers.clone(), artifacts.clone(), agents.clone())
                .with_grants(registry.grants.clone())
                .with_incidents(incidents.clone());
        for me in auth.principals() {
            store
                .ensure_actor(&Actor {
                    id: me.id,
                    name: me.name.clone(),
                })
                .await?;
        }
        let slots = std::thread::available_parallelism().map_or(1, |n| n.get().clamp(1, 4));
        Ok(Self {
            auth,
            store,
            registry,
            artifacts,
            agents,
            incidents,
            dispatcher,
            planning: Arc::new(Semaphore::new(slots)),
        })
    }

    /// Bound CPU and memory concurrency for large matrix and report requests.
    /// The permit lives through cancellation until the operation finishes.
    pub async fn compute<T: Send + 'static>(
        &self,
        job: impl FnOnce() -> StorageResult<T> + Send + 'static,
    ) -> StorageResult<T> {
        let permit = self
            .planning
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| Error::Conflict("The service is shutting down".into()))?;
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            job()
        })
        .await
        .map_err(|error| Error::Internal(error.into()))?
    }

    pub async fn shutdown(&self) {
        self.planning.close();
        self.incidents.shutdown().await;
        self.agents.shutdown().await;
        self.dispatcher.shutdown().await;
    }
}

impl Service {
    /// Only call once, under the installation lock and before opening the API.
    /// Prefer a current owner when multiple operators can see the same Target.
    pub async fn recover(&self) -> StorageResult<()> {
        use airstrike_model::Access;
        use std::collections::BTreeMap;
        let mut schedules = BTreeMap::new();
        for me in self.auth.principals() {
            for target in self.store.targets(me.id).await? {
                if !target.archived && target.access >= Access::Operator {
                    let choice = (target.access, me.id);
                    let best = schedules.entry(target.id).or_insert(choice);
                    *best = (*best).max(choice);
                }
            }
        }
        let mut pending = Vec::new();
        for (id, (_, actor)) in schedules {
            let scope = self.store.scope(actor, id);
            self.agents
                .resume_iterations(&scope, &self.store, &self.auth, &self.dispatcher)
                .await?;
            self.agents.recover(&scope).await?;
            self.incidents.recover(&scope).await?;
            if !scope.work().await?.is_empty() {
                pending.push(scope);
            }
        }
        for scope in pending {
            self.dispatcher.spawn(scope)
        }
        Ok(())
    }
}
