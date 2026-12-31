//! Trusted routes to isolated AirStrike workers.
mod client;
mod protocol;
mod transfer;
mod worker;

pub use client::run;
pub use worker::worker;

use anyhow::{Result, ensure};
use serde::{Deserialize, Deserializer, Serialize};

/// An installation-owned SSH alias. Only backend configuration may supply a route.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuthorizedRemote {
    #[serde(deserialize_with = "read_alias")]
    alias: String,
    /// Launch the private installation relative to the SSH login directory.
    #[serde(default)]
    user_install: bool,
}

impl AuthorizedRemote {
    /// Require one simple alias in the operator's SSH configuration.
    pub fn new(alias: impl Into<String>) -> Result<Self> {
        let alias = alias.into();
        ensure!(
            alias.len() <= 128
                && alias.starts_with(|c: char| c.is_ascii_alphanumeric())
                && alias
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)),
            "expected one SSH alias of at most 128 characters"
        );
        Ok(Self {
            alias,
            user_install: false,
        })
    }
}

fn read_alias<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    AuthorizedRemote::new(String::deserialize(deserializer)?)
        .map(|remote| remote.alias)
        .map_err(serde::de::Error::custom)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{from_value, json};

    #[test]
    fn only_an_operator_alias_selects_the_ssh_route() {
        let route = AuthorizedRemote::new("build_linux-2.private").unwrap();
        let configured: AuthorizedRemote =
            from_value(json!({"alias": "build_linux-2.private"})).unwrap();
        assert_eq!(route, configured);
        assert!(from_value::<AuthorizedRemote>(json!({"alias":"build","command":"sh"})).is_err());
        for alias in [
            "",
            "-oStrictHostKeyChecking=no",
            "-V",
            "user@build",
            "build\nnow",
            "build:22",
            "build --help",
            "build;sh",
            "../build",
            &"x".repeat(129),
        ] {
            assert!(AuthorizedRemote::new(alias).is_err());
            assert!(from_value::<AuthorizedRemote>(json!({"alias": alias})).is_err());
        }
    }
}
