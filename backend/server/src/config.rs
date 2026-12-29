//! Operator-controlled settings. No Target definition can grant a new
//! capability, open a project path or select an arbitrary provider endpoint.

use crate::auth::{Auth, Principal};
use airstrike_core::validation::valid_key;
use airstrike_workers::WorkerProfile;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    net::SocketAddr,
    path::{Path, PathBuf},
};
use url::Url;
use uuid::Uuid;

mod init;
mod providers;
pub use init::{initialize, issue_token, private_directory};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub data_dir: PathBuf,
    pub listen: SocketAddr,
    /// Restricted service connection for serving and offline verification.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub database_url: Option<String>,
    pub web_dir: Option<PathBuf>,
    #[serde(default)]
    pub origins: Vec<String>,
    pub principals: Vec<Principal>,
    #[serde(default)]
    pub workers: Vec<WorkerConfig>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub targets: Vec<TargetConfig>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WorkerConfig {
    pub key: String,
    pub target_id: Option<Uuid>,
    pub profile: WorkerProfile,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TargetConfig {
    pub id: Uuid,
    /// Permit automatic Solver consultation after deterministic recovery fails.
    #[serde(default)]
    pub auto_investigate: bool,
    pub source_root: Option<PathBuf>,
    pub codex_binary: Option<PathBuf>,
    /// Explicit Unix file-backed login grant. Never supplied by a Target.
    pub codex_login_home: Option<PathBuf>,
    pub opencode_endpoint: Option<String>,
    pub opencode_password_file: Option<PathBuf>,
}

impl Config {
    pub fn read(path: &Path) -> Result<Self> {
        let input =
            std::fs::read_to_string(path).context("Cannot read the operator configuration")?;
        // A TOML error's display text can include secrets from command settings.
        let config: Config = toml::from_str(&input).map_err(|err| {
            let line = err.span().map(|s| {
                input.as_bytes()[..s.start.min(input.len())]
                    .iter()
                    .filter(|b| **b == b'\n')
                    .count()
                    + 1
            });
            anyhow::anyhow!(
                "Invalid operator configuration around line {}",
                line.unwrap_or(1)
            )
        })?;
        config.validate()?;
        Ok(config)
    }

    pub fn validate(&self) -> Result<()> {
        Auth::new(&self.principals)?;
        if let Some(raw) = &self.database_url {
            ensure!(
                Url::parse(raw).is_ok_and(|url| {
                    matches!(url.scheme(), "postgres" | "postgresql")
                        && url.has_host()
                        && !url.username().is_empty()
                        && !url.path().trim_matches('/').is_empty()
                        && url.fragment().is_none()
                }),
                "Set database_url to a PostgreSQL URL with a service user, host and database"
            );
        }
        ensure!(
            self.data_dir.is_absolute(),
            "Use an absolute data directory"
        );
        for origin in &self.origins {
            let url = Url::parse(origin).context("Invalid browser origin")?;
            ensure!(
                matches!(url.scheme(), "http" | "https")
                    && url.origin().ascii_serialization() == *origin,
                "Use a complete HTTP or HTTPS origin without a path"
            );
        }
        let mut keys = BTreeSet::new();
        let mut local_identity = None;
        for worker in &self.workers {
            ensure!(
                valid_key(&worker.key) && keys.insert(&worker.key),
                "Worker keys must be valid and unique"
            );
            ensure!(
                worker.target_id.is_none_or(|id| !id.is_nil()),
                "Invalid worker grant"
            );
            let identity = worker.profile.identity.trim();
            ensure!(
                !identity.is_empty(),
                "Each worker needs a stable Host identity"
            );
            if worker.profile.ssh.is_none() {
                ensure!(
                    *local_identity.get_or_insert(identity) == identity,
                    "All aliases for the local Host must have one identity"
                );
            }
        }
        let mut ids = BTreeSet::new();
        let mut endpoints = BTreeSet::new();
        for target in &self.targets {
            ensure!(
                !target.id.is_nil() && ids.insert(target.id),
                "Duplicate or invalid Target grant"
            );
            ensure!(
                !target.auto_investigate
                    || target.codex_binary.is_some()
                    || target.opencode_endpoint.is_some(),
                "Automatic investigation requires a Target provider"
            );
            ensure!(
                target.codex_login_home.is_none() || cfg!(unix) && target.codex_binary.is_some(),
                "codex_login_home requires a Codex binary on a Unix server"
            );
            for path in [
                &target.source_root,
                &target.codex_binary,
                &target.codex_login_home,
                &target.opencode_password_file,
            ]
            .into_iter()
            .flatten()
            {
                ensure!(path.is_absolute(), "Target grants require absolute paths");
            }
            if let Some(endpoint) = &target.opencode_endpoint {
                let url = Url::parse(endpoint).context("Invalid OpenCode endpoint")?;
                ensure!(
                    url.scheme() == "http"
                        && url.host_str() == Some("127.0.0.1")
                        && url.origin().ascii_serialization() == *endpoint
                        && endpoints.insert(endpoint),
                    "Each OpenCode connection needs a dedicated loopback HTTP origin"
                );
            } else {
                ensure!(
                    target.opencode_password_file.is_none(),
                    "Configure OpenCode before providing its password file"
                );
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings() -> Config {
        Config {
            data_dir: std::env::temp_dir(),
            listen: "127.0.0.1:8484".parse().unwrap(),
            database_url: None,
            web_dir: None,
            origins: vec![],
            principals: vec![Principal::issue("Owner".into(), true).0],
            targets: vec![],
            workers: vec![],
        }
    }

    #[test]
    fn optional_database_url_selects_postgres_and_keeps_credentials_out_of_errors() {
        let mut config = settings();
        let original = toml::to_string(&config).unwrap();
        assert!(!original.contains("database_url"));
        let url = "postgresql://airstrike_service@127.0.0.1:5432/airstrike";
        config = toml::from_str(&format!("database_url = '{url}'\n{original}")).unwrap();
        config.validate().unwrap();
        assert_eq!(config.database_url.as_deref(), Some(url));
        for bad in ["", "https://u:secret@host/db", "postgres://u:secret@host/"] {
            config.database_url = Some(bad.into());
            let error = config.validate().unwrap_err().to_string();
            assert!(error.contains("database_url") && !error.contains("secret"));
        }
    }

    #[test]
    fn aliases_cannot_turn_one_local_host_into_two() {
        let mut config = settings();
        for key in ["first", "second"] {
            config.workers.push(WorkerConfig {
                key: key.into(),
                target_id: None,
                profile: WorkerProfile {
                    identity: key.into(),
                    ..Default::default()
                },
            });
        }
        assert!(config.validate().is_err());
        config.workers[0].profile.identity = "second".into();
        config.validate().unwrap();
    }

    #[test]
    fn investigation_requires_both_explicit_consent_and_a_provider() {
        let mut config = settings();
        let mut grant: TargetConfig =
            toml::from_str(&format!("id = '{}'", Uuid::now_v7())).unwrap();
        assert!(!grant.auto_investigate);
        grant.auto_investigate = true;
        config.targets.push(grant);
        assert!(config.validate().is_err());
        config.targets[0].opencode_endpoint = Some("http://127.0.0.1:8800".into());
        config.validate().unwrap();
    }

    #[test]
    fn reject_shared_provider_sessions_and_ambiguous_browser_origins() {
        let mut config = settings();
        for _ in 0..2 {
            config.targets.push(TargetConfig {
                id: Uuid::now_v7(),
                auto_investigate: false,
                source_root: None,
                codex_binary: None,
                codex_login_home: None,
                opencode_endpoint: Some("http://127.0.0.1:8800".into()),
                opencode_password_file: None,
            });
        }
        assert!(config.validate().is_err());
        config.targets.pop();
        config.origins.push("https://example.org".into());
        config.validate().unwrap();
        for origin in [
            "*",
            "file:///var/tmp",
            "https://example.org/app",
            "https://user@example.org",
        ] {
            config.origins = vec![origin.into()];
            assert!(config.validate().is_err());
        }
    }

    #[test]
    fn invalid_toml_does_not_expose_raw_values() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bad.toml");
        std::fs::write(&path, "private = 'sensitive config text").unwrap();
        let message = Config::read(&path).err().unwrap().to_string();
        assert!(message.contains("line 1"));
        assert!(!message.contains("sensitive"));
    }
}
