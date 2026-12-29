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
            if let Some(home) = &target.codex_login_home {
                let canonical = home
                    .canonicalize()
                    .context("Cannot resolve codex_login_home")?;
                ensure!(
                    &canonical == home
                        && canonical.is_dir()
                        && !canonical.starts_with(&self.data_dir)
                        && !self.data_dir.starts_with(&canonical),
                    "Use a separate, canonical Codex login home outside AirStrike state"
                );
                #[cfg(unix)]
                {
                    use std::os::unix::fs::MetadataExt;
                    let meta = canonical.metadata()?;
                    ensure!(
                        meta.uid() == rustix::process::geteuid().as_raw()
                            && meta.mode() & 0o077 == 0,
                        "Use a private Codex login directory owned by the server account"
                    );
                }
                private.push(canonical);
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
                let base = self.data_dir.join("providers").join(grant.id.to_string());
                let connection = if let Some(home) = &grant.codex_login_home {
                    // Never put shared login links into a dedicated login home.
                    // Changing the grant starts a separate provider workspace.
                    let key = airstrike_model::digest(&home.to_string_lossy());
                    Connection::CodexWithLogin {
                        binary: binary.clone(),
                        state_dir: private_directory(&base.join("codex-login").join(key))?,
                        login_home: home.clone(),
                    }
                } else {
                    Connection::Codex {
                        binary: binary.clone(),
                        state_dir: private_directory(&base.join("codex"))?,
                    }
                };
                connections.insert((grant.id, Provider::Codex), connection);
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
            codex_login_home: None,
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

    #[cfg(unix)]
    #[test]
    fn existing_codex_login_requires_an_explicit_private_operator_grant() {
        use std::os::unix::fs::{PermissionsExt, symlink};

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("operator/server.toml");
        let data = dir.path().join("state");
        initialize(&path, &data, None).unwrap();
        let mut config = Config::read(&path).unwrap();
        let home = private_directory(&dir.path().join("account")).unwrap();
        let grant: TargetConfig = toml::from_str(&format!(
            "id = '{}'\ncodex_login_home = '{}'",
            Uuid::now_v7(),
            home.display()
        ))
        .unwrap();
        config.targets.push(grant);
        assert!(config.validate().is_err());
        config.targets[0].codex_binary = Some("/bin/false".into());
        config.validate().unwrap();
        config.check_paths(&path).unwrap();
        config.web_dir = Some(home.clone());
        assert!(config.check_paths(&path).is_err());
        config.web_dir = None;
        config.targets[0].source_root = Some(home.clone());
        assert!(config.check_paths(&path).is_err());
        config.targets[0].source_root = None;
        fs::set_permissions(&home, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(config.check_paths(&path).is_err());
        fs::set_permissions(&home, fs::Permissions::from_mode(0o700)).unwrap();
        let alias = dir.path().join("alias");
        symlink(home, &alias).unwrap();
        config.targets[0].codex_login_home = Some(alias);
        assert!(config.check_paths(&path).is_err());
        config.targets[0].codex_login_home = Some(data);
        assert!(config.check_paths(&path).is_err());
        config.targets[0].codex_login_home = Some("relative".into());
        assert!(config.validate().is_err());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn login_grants_use_separate_target_state_and_never_fall_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("operator/server.toml");
        let data = dir.path().join("state");
        initialize(&path, &data, None).unwrap();
        let mut config = Config::read(&path).unwrap();
        let home = private_directory(&dir.path().join("account")).unwrap();
        let ids = [Uuid::now_v7(), Uuid::now_v7()];
        for id in ids {
            config.targets.push(TargetConfig {
                id,
                auto_investigate: false,
                source_root: None,
                codex_binary: Some("/bin/false".into()),
                codex_login_home: Some(home.clone()),
                opencode_endpoint: None,
                opencode_password_file: None,
            });
        }
        config.check_paths(&path).unwrap();
        let registry = Registry::new(&config).unwrap();
        let agents = config.agents(&registry).unwrap();
        for id in ids {
            let catalog = agents
                .models(id)
                .await
                .into_iter()
                .find(|item| item.provider == Provider::Codex)
                .unwrap();
            assert!(!catalog.available);
            assert!(catalog.message.contains("local Codex account"));
            assert!(!catalog.message.contains(home.to_str().unwrap()));
            let state = data.join("providers").join(id.to_string());
            assert!(state.join("codex-login").is_dir());
            assert!(!state.join("codex").exists());
        }
        let other = agents.models(Uuid::now_v7()).await;
        assert!(
            other
                .iter()
                .all(|item| item.message.contains("not connected"))
        );
        config.targets[0].codex_login_home = None;
        config.agents(&registry).unwrap();
        assert!(
            data.join("providers")
                .join(ids[0].to_string())
                .join("codex")
                .is_dir()
        );
    }
}
