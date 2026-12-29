//! Operator configuration. This file is deliberately separate from the wire
//! protocol and Target-editable definitions. None of these values are logged.

use std::{collections::BTreeMap, path::PathBuf};

use airstrike_model::{Binding, Transport};
use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct WorkerProfile {
    /// Same durable identity for every alias of a dedicated host.
    pub identity: String,
    pub label: String,
    pub platform: String,
    pub architecture: String,
    pub commands: BTreeMap<String, CommandSpec>,
    pub allowed_origins: Vec<String>,
    pub browser: Option<BrowserConfig>,
    pub ssh: Option<SshConfig>,
    pub allow_scripts: bool,
    pub max_timeout_ms: u64,
    /// Additional literal values to mask in text evidence.
    pub redact: Vec<String>,
}

impl Default for WorkerProfile {
    fn default() -> Self {
        Self {
            identity: String::new(),
            label: String::new(),
            platform: String::new(),
            architecture: String::new(),
            commands: BTreeMap::new(),
            allowed_origins: vec![],
            browser: None,
            ssh: None,
            allow_scripts: false,
            max_timeout_ms: 120_000,
            redact: vec![],
        }
    }
}

impl WorkerProfile {
    /// Explicit allowlist projection. Only use after profile validation.
    pub(crate) fn binding(&self, key: &str) -> Binding {
        let remote = self.ssh.is_some();
        let declared = |value: &str, local: &str| {
            if value.is_empty() && !remote {
                local.to_string()
            } else {
                value.to_string()
            }
        };
        Binding {
            key: key.into(),
            name: if self.label.is_empty() {
                key.into()
            } else {
                self.label.clone()
            },
            transport: if remote {
                Transport::Ssh
            } else {
                Transport::Local
            },
            platform: declared(&self.platform, std::env::consts::OS),
            architecture: declared(&self.architecture, std::env::consts::ARCH),
            commands: self.commands.keys().cloned().collect(),
            origins: self.allowed_origins.clone(),
            browser: self.browser.is_some(),
            sandbox: self.allow_scripts && (remote || crate::sandbox::available()),
            enabled: true,
        }
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CommandSpec {
    pub executable: PathBuf,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    /// Operator has independently isolated this fixture. Bypasses bubblewrap.
    pub trusted: bool,
    /// Earlier phase outputs to stage, in the operator's declared order.
    pub inputs: Vec<String>,
    /// Require output.bin on a successful build or fixture command.
    pub publish: bool,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BrowserConfig {
    pub executable: PathBuf,
    pub node: PathBuf,
    pub chromium: PathBuf,
    /// Only explicitly staged fixtures should reside in this directory.
    pub upload_dir: Option<PathBuf>,
}

impl Default for BrowserConfig {
    fn default() -> Self {
        Self {
            executable: PathBuf::new(),
            node: PathBuf::new(),
            chromium: "/usr/bin/chromium".into(),
            upload_dir: None,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SshConfig {
    pub host: String,
    #[serde(default = "default_port")]
    pub port: u16,
    pub user: String,
    pub identity_file: PathBuf,
    pub known_hosts: PathBuf,
    /// Absolute path on the remote Host. Defaults to airstrike-worker on PATH.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worker_path: Option<PathBuf>,
    /// Absolute remote path passed to the worker's --config option.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config_path: Option<PathBuf>,
}

fn default_port() -> u16 {
    22
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{from_value, json, to_string};

    #[test]
    fn local_capabilities_default_to_deny_and_reject_unknown_keys() {
        let profile: WorkerProfile = from_value(json!({"identity":"test"})).unwrap();
        let binding = profile.binding("local");
        assert!(!binding.sandbox && !binding.browser);
        assert_eq!(binding.transport, Transport::Local);
        assert_eq!(binding.platform, std::env::consts::OS);
        assert!(binding.commands.is_empty() && binding.origins.is_empty());
        assert_eq!(profile.max_timeout_ms, 120_000);
        let command: CommandSpec = from_value(json!({"trusted":true})).unwrap();
        assert!(!command.publish && command.inputs.is_empty());
        assert!(from_value::<WorkerProfile>(json!({"allow_script":true})).is_err());
    }

    #[test]
    fn public_binding_omits_private_connection_and_command_settings() {
        let profile: WorkerProfile = from_value(json!({
            "identity":"private-identity",
            "commands":{"verify":{"executable":"/private/program","env":{"KEY":"private-value"},"args":["private-arg"]}},
            "browser":{"node":"/private/node","executable":"/private/browser","upload_dir":"/private/uploads"},
            "redact":["private-literal"],
            "ssh":{"host":"private.example.com","user":"private-user","identity_file":"/private/key","known_hosts":"/private/pins"}
        })).unwrap();
        let binding = profile.binding("remote");
        assert_eq!(binding.commands, ["verify"]);
        assert_eq!(binding.transport, Transport::Ssh);
        assert_eq!(profile.ssh.unwrap().port, 22);
        assert!(binding.architecture.is_empty());
        assert!(!to_string(&binding).unwrap().contains("private"));
    }
}
