//! Resolve Host capabilities and operator grants on the server. The client can
//! choose only a binding from the public projection for its own Target.

use crate::{config::Config, dispatcher::check_host};
use airstrike_model::{Binding, Definition, Host};
use airstrike_storage::{Error, Result as StorageResult};
use airstrike_workers::Worker;
use std::{collections::BTreeMap, sync::Arc};
use uuid::Uuid;

#[derive(Clone)]
pub struct Registry {
    pub workers: Arc<BTreeMap<String, Worker>>,
    pub grants: Arc<BTreeMap<String, Uuid>>,
    pub bindings: Arc<BTreeMap<String, Binding>>,
}

impl Registry {
    pub fn new(config: &Config) -> anyhow::Result<Self> {
        config.validate()?;
        let mut workers = BTreeMap::new();
        let mut grants = BTreeMap::new();
        let mut bindings = BTreeMap::new();
        for item in &config.workers {
            let key = &item.key;
            let worker = Worker::new(item.profile.clone(), config.data_dir.clone())?;
            if let Some(id) = item.target_id {
                grants.insert(key.clone(), id);
            }
            bindings.insert(key.clone(), worker.binding(key));
            workers.insert(key.clone(), worker);
        }
        Ok(Self {
            workers: workers.into(),
            grants: grants.into(),
            bindings: bindings.into(),
        })
    }

    pub fn identities(&self) -> BTreeMap<String, String> {
        self.workers
            .iter()
            .map(|(key, worker)| (key.clone(), worker.profile().identity.clone()))
            .collect()
    }

    pub fn visible(&self, target: Uuid) -> Vec<Binding> {
        self.bindings
            .iter()
            .filter(|(key, _)| self.grants.get(*key).is_none_or(|id| *id == target))
            .map(|(_, binding)| binding.clone())
            .collect()
    }

    pub fn worker(&self, target: Uuid, host: &Host) -> StorageResult<&Worker> {
        let unavailable = || Error::Invalid("Worker is unavailable to this Target".into());
        let binding = self.bindings.get(&host.binding).ok_or_else(unavailable)?;
        check_host(target, host, binding, &self.grants).map_err(Error::Invalid)?;
        self.workers.get(&host.binding).ok_or_else(unavailable)
    }

    /// Disabled Hosts still reserve their binding until an owner removes it.
    pub fn check(&self, target: Uuid, def: &Definition) -> StorageResult<()> {
        for host in &def.hosts {
            if host.binding.is_empty() {
                continue;
            }
            let mut enrolled = host.clone();
            enrolled.disabled = false;
            self.worker(target, &enrolled)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::initialize;

    #[test]
    fn a_worker_grant_applies_to_discovery_enrollment_and_probe() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("operator/config.toml");
        initialize(&path, &dir.path().join("data"), None).unwrap();
        let mut config = Config::read(&path).unwrap();
        let target = Uuid::now_v7();
        let other = Uuid::now_v7();
        config.workers[0].target_id = Some(target);
        config.workers[0]
            .profile
            .redact
            .push("private credential".into());
        let registry = Registry::new(&config).unwrap();
        assert_eq!(registry.visible(target).len(), 1);
        assert!(
            !serde_json::to_string(&registry.visible(target))
                .unwrap()
                .contains("private credential")
        );
        assert!(registry.visible(other).is_empty());
        let mut definition = Definition::default();
        let mut host = Host {
            key: "h".into(),
            binding: "local".into(),
            test: true,
            ..Default::default()
        };
        assert!(registry.worker(target, &host).is_ok());
        assert!(registry.worker(other, &host).is_err());
        host.disabled = true;
        assert!(registry.worker(target, &host).is_err());
        definition.hosts.push(host);
        assert!(registry.check(target, &definition).is_ok());
        assert!(registry.check(other, &definition).is_err());
    }
}
