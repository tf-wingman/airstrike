//! Bind provider accounts and source grants to immutable Target IDs. A path
//! typed into a Target editor never enters this module.

use super::{Config, private_directory};
use crate::{agents::Agents, discovery::Sources, registry::Registry};
use airstrike_model::Provider;
use airstrike_providers::Connection;
use anyhow::{Context, Result, ensure};
use std::{collections::BTreeMap, fs, path::Path};

impl Config {
    /// Keep public assets, source excerpts and private operator files separate.
    pub fn check_paths(&self, config_file: &Path) -> Result<()> {
        let data = private_directory(&self.data_dir)?;
        let config_file = config_file.canonicalize()?;
        let config_dir = config_file
            .parent()
            .context("Missing configuration directory")?;
        let mut private = vec![data, config_dir.to_owned()];
        for target in &self.targets {
            if let Some(path) = &target.opencode_password_file {
                private.push(path.canonicalize()?);
            }
        }
        for worker in &self.workers {
            if let Some(ssh) = &worker.profile.ssh {
                private.push(ssh.identity_file.canonicalize()?);
            }
        }
        let web = self
            .web_dir
            .as_ref()
            .map(|dir| dir.canonicalize())
            .transpose()?;
        for directory in self
            .targets
            .iter()
            .filter_map(|t| t.source_root.as_ref())
            .chain(web.as_ref())
        {
            let root = directory.canonicalize()?;
            ensure!(
                root.is_dir()
                    && !private
                        .iter()
                        .any(|p| p.starts_with(&root) || root.starts_with(p)),
                "Keep source snapshots and web assets separate from private configuration, secrets and runtime data"
            );
        }
        Ok(())
    }

    pub fn agents(&self, registry: &Registry) -> Result<Agents> {
        let mut connections = BTreeMap::new();
        let mut roots = BTreeMap::new();
        for grant in &self.targets {
            if let Some(root) = &grant.source_root {
                roots.insert(grant.id, root.clone());
            }
            if let Some(binary) = &grant.codex_binary {
                let state_dir = private_directory(
                    &self
                        .data_dir
                        .join("providers")
                        .join(grant.id.to_string())
                        .join("codex"),
                )?;
                connections.insert(
                    (grant.id, Provider::Codex),
                    Connection::Codex {
                        binary: binary.clone(),
                        state_dir,
                    },
                );
            }
            if let Some(endpoint) = &grant.opencode_endpoint {
                let password = grant
                    .opencode_password_file
                    .as_deref()
                    .map(read_password)
                    .transpose()?;
                connections.insert(
                    (grant.id, Provider::Opencode),
                    Connection::OpenCode {
                        endpoint: endpoint.clone(),
                        password,
                    },
                );
            }
        }
        Ok(Agents::new(connections, Sources::new(roots)?)
            .with_bindings(registry.bindings.clone(), registry.grants.clone()))
    }
}

fn read_password(path: &Path) -> Result<String> {
    let metadata = fs::symlink_metadata(path)?;
    ensure!(
        metadata.is_file() && metadata.len() <= 4096,
        "Use a small regular password file"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        ensure!(
            metadata.mode() & 0o077 == 0,
            "OpenCode password file must be private"
        );
    }
    let input = fs::read_to_string(path)?;
    let secret = input.trim_end_matches(['\n', '\r']);
    ensure!(
        !secret.is_empty() && !secret.contains(['\r', '\n', '\0']),
        "Invalid OpenCode password file"
    );
    Ok(secret.to_owned())
}

#[cfg(test)]
mod tests {
    use super::super::{TargetConfig, initialize};
    use super::*;
    use uuid::Uuid;

    #[test]
    fn never_serve_or_send_private_service_state_to_a_provider() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("operator/server.toml");
        let data = dir.path().join("state");
        initialize(&path, &data, None).unwrap();
        let mut config = Config::read(&path).unwrap();
        config.check_paths(&path).unwrap();
        config.web_dir = Some(dir.path().to_owned());
        assert!(config.check_paths(&path).is_err());
        config.web_dir = None;
        config.targets.push(TargetConfig {
            id: Uuid::now_v7(),
            auto_investigate: false,
            source_root: Some(data),
            codex_binary: None,
            opencode_endpoint: None,
            opencode_password_file: None,
        });
        assert!(config.check_paths(&path).is_err());
    }

    #[tokio::test]
    async fn disabled_providers_stay_offline_for_unconfigured_targets() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("operator/server.toml");
        initialize(&path, &dir.path().join("data"), None).unwrap();
        let config = Config::read(&path).unwrap();
        let registry = Registry::new(&config).unwrap();
        let catalogs = config
            .agents(&registry)
            .unwrap()
            .models(Uuid::now_v7())
            .await;
        assert_eq!(catalogs.len(), 2);
        assert!(catalogs.iter().all(|c| !c.available && c.models.is_empty()));
    }
}
