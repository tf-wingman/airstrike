//! Installation-owned settings. Public APIs expose targets without their SSH routes.
use airstrike_codex::Transport;
use airstrike_executor::Target;
use airstrike_remote::AuthorizedRemote;
use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use sqlx::{
    PgPool,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    net::Ipv4Addr,
    num::NonZeroU32,
    path::{Path, PathBuf},
};

const FILE: &str = "conf/airstrike.conf";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub user: String,
    pub port: u16,
    pub lan_ip: Option<Ipv4Addr>,
    pub scratch: PathBuf,
    pub transport: Connection,
    pub codex_turn_timeout_secs: Option<NonZeroU32>,
    database: Database,
    pub targets: Vec<Target>,
    #[serde(default)]
    pub remote: BTreeMap<String, AuthorizedRemote>,
    #[serde(default)]
    pub packages: Vec<Package>,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Connection {
    Proxy,
    Stdio,
}

impl From<Connection> for Transport {
    fn from(value: Connection) -> Self {
        match value {
            Connection::Proxy => Self::Proxy,
            Connection::Stdio => Self::Stdio,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Database {
    host: String,
    port: u16,
    user: String,
    password: String,
    name: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Package {
    pub tests: PathBuf,
    pub directory: PathBuf,
}

fn id(value: &str) -> bool {
    (1..=128).contains(&value.len())
        && value.starts_with(|c: char| c.is_ascii_alphanumeric())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
}

impl Config {
    #[cfg(test)]
    pub(crate) fn fixture() -> Result<Self> {
        Self::parse(
            &include_str!("../../../conf/airstrike.example.conf")
                .replace("<local PostgreSQL password>", "unused"),
        )
    }

    pub fn load(root: &Path) -> Result<Self> {
        let path = root.join(FILE);
        let data = fs::read_to_string(&path).with_context(|| format!("Cannot open {FILE}"))?;
        Self::parse(&data)
    }

    fn parse(data: &str) -> Result<Self> {
        // Never include TOML error excerpts. A bad line can contain the complete password.
        let cfg: Self = toml::from_str(data).map_err(|error: toml::de::Error| {
            let line = error.span().map_or(1, |s| {
                data[..s.start.min(data.len())].lines().count().max(1)
            });
            let key = error
                .message()
                .strip_prefix("missing field `")
                .and_then(|m| m.split_once('`'))
                .map(|(k, _)| k)
                .filter(|key| id(key));
            if let Some(key) = key {
                anyhow::anyhow!("{FILE}: missing setting {key}")
            } else {
                anyhow::anyhow!("{FILE}: invalid setting near line {line}")
            }
        })?;
        ensure!(
            !cfg.user.trim().is_empty()
                && cfg.user.chars().count() <= 128
                && !cfg.user.chars().any(char::is_control),
            "{FILE}: invalid user"
        );
        ensure!(cfg.port > 0, "{FILE}: invalid port");
        ensure!(
            cfg.lan_ip.is_none_or(|ip| ip.is_private()),
            "{FILE}: lan_ip must be a private IPv4 address"
        );
        ensure!(
            cfg.scratch.is_absolute(),
            "{FILE}: scratch requires an absolute directory"
        );
        let db = &cfg.database;
        ensure!(
            matches!(db.host.as_str(), "localhost" | "127.0.0.1" | "::1"),
            "{FILE}: database.host must be local"
        );
        ensure!(db.port > 0, "{FILE}: invalid database.port");
        ensure!(id(&db.user), "{FILE}: invalid database.user");
        ensure!(id(&db.name), "{FILE}: invalid database.name");
        ensure!(
            !db.password.is_empty() && db.password != "<local PostgreSQL password>",
            "{FILE}: set database.password"
        );
        let mut ids = BTreeSet::new();
        for target in &cfg.targets {
            ensure!(
                id(&target.id) && ids.insert(target.id.as_str()),
                "{FILE}: invalid or repeated targets.id"
            );
            ensure!(
                !target.build.trim().is_empty(),
                "{FILE}: missing targets.build"
            );
            ensure!(
                target
                    .capabilities
                    .iter()
                    .chain(target.resources.iter())
                    .all(|v| id(v)),
                "{FILE}: invalid capability or resource"
            );
            if target.id != "local"
                && !target.runners.is_empty()
                && !cfg.remote.contains_key(&target.id)
            {
                bail!(
                    "{FILE}: target {} needs an explicit remote alias",
                    target.id
                );
            }
        }
        ensure!(
            cfg.remote
                .keys()
                .all(|id| id != "local" && ids.contains(id.as_str())),
            "{FILE}: unexpected remote route"
        );
        let mut workspaces = BTreeSet::new();
        for package in &cfg.packages {
            ensure!(
                package.tests.is_absolute()
                    && package.directory.is_absolute()
                    && workspaces.insert(&package.tests),
                "{FILE}: invalid packages.tests or packages.directory"
            );
        }
        Ok(cfg)
    }

    pub async fn connect(&self) -> Result<PgPool> {
        let db = &self.database;
        let options = PgConnectOptions::new()
            .host(&db.host)
            .port(db.port)
            .username(&db.user)
            .password(&db.password)
            .database(&db.name)
            .application_name("airstrike");
        let pool = PgPoolOptions::new()
            .max_connections(16)
            .connect_with(options)
            .await
            .map_err(|_| {
                anyhow::anyhow!("Check {FILE} database settings and local PostgreSQL access")
            })?;
        sqlx::migrate!("../db/migrations")
            .run(&pool)
            .await
            .context("Cannot apply the AirStrike database schema")?;
        Ok(pool)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const EXAMPLE: &str = include_str!("../../../conf/airstrike.example.conf");
    fn sample() -> String {
        EXAMPLE.replace("<local PostgreSQL password>", "do-not-print")
    }

    #[test]
    fn configuration_errors_do_not_show_the_secret() {
        let message = |s: &str| Config::parse(s).err().unwrap().to_string();
        assert!(message(EXAMPLE).contains("database.password"));
        assert!(Config::parse(&sample()).is_ok());
        for text in [
            sample().replace("do-not-print\"", "do-not-print"),
            sample().replace("host =", "wrong ="),
            sample().replace("localhost", "not-local"),
        ] {
            let error = message(&text);
            assert!(error.contains(FILE) && !error.contains("do-not-print"));
        }
    }

    #[test]
    fn lan_access_requires_an_explicit_private_address() {
        let parse = |ip: &str| Config::parse(&format!("lan_ip = \"{ip}\"\n{}", sample()));
        assert!(Config::parse(&sample()).unwrap().lan_ip.is_none());
        assert_eq!(
            parse("192.168.2.10").unwrap().lan_ip,
            Some(Ipv4Addr::new(192, 168, 2, 10))
        );
        for address in ["0.0.0.0", "127.0.0.1", "203.0.113.1", "localhost"] {
            assert!(parse(address).is_err());
        }
    }

    #[test]
    fn an_optional_agent_time_limit_must_be_positive() {
        let parse =
            |value| Config::parse(&format!("codex_turn_timeout_secs = {value}\n{}", sample()));
        assert_eq!(
            parse(900).unwrap().codex_turn_timeout_secs.unwrap().get(),
            900
        );
        assert!(parse(0).is_err());
        assert!(parse(-1).is_err());
        assert!(
            Config::parse(&sample())
                .unwrap()
                .codex_turn_timeout_secs
                .is_none()
        );
    }

    #[test]
    fn hosts_require_explicit_trusted_routes() {
        let missing = sample().replace("id = \"local\"", "id = \"builder\"");
        assert!(Config::parse(&missing).is_err());
        let manual = missing.replace("[\"pytest\", \"cargo\", \"playwright\"]", "[]");
        let parsed = Config::parse(&manual).unwrap();
        assert!(parsed.targets[0].runners.is_empty() && parsed.remote.is_empty());
        assert!(Config::parse(&manual.replace("Local sandbox", " ")).is_err());
        let remote = missing + "\n[remote.builder]\nalias = \"worker\"";
        assert!(Config::parse(&remote).is_ok());
        assert!(Config::parse(&remote.replace("worker", "-ounsafe")).is_err());
    }
}
