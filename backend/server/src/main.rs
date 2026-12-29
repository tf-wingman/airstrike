//! AirStrike service operator entry point.

use airstrike_server::config::{Config, initialize, issue_token};
use airstrike_storage::Store;
use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use std::{env, path::PathBuf};

mod instance;
mod verify;

#[derive(Parser)]
#[command(
    name = "airstrike-server",
    version,
    about = "Manage an AirStrike installation"
)]
struct Args {
    /// Path to the private operator TOML file.
    #[arg(long, env = "AIRSTRIKE_CONFIG", global = true)]
    config: Option<PathBuf>,
    #[command(subcommand)]
    command: Action,
}

#[derive(Subcommand)]
enum Action {
    /// Serve the HTTP API and optional built web client.
    Serve,
    /// Create a private token file and print the TOML for a non-admin login.
    IssueToken { name: String },
    /// Create a local operator login and an echo-only Host profile.
    Init {
        #[arg(long)]
        data_dir: Option<PathBuf>,
        /// Built SPA assets, normally clients/web/dist.
        #[arg(long)]
        web_dir: Option<PathBuf>,
    },
    /// Apply bundled migrations with AIRSTRIKE_MIGRATION_URL.
    Migrate,
    /// Check operator settings without starting workers or calling a model.
    Check,
    /// With the API stopped, replay runs and verify their evidence for configured owners.
    Verify {
        /// Verify just this Target. Fail if no configured principal owns it.
        #[arg(long)]
        target: Option<uuid::Uuid>,
        /// Reconstruct and check every stored revision as well as the latest state.
        #[arg(long)]
        history: bool,
    },
}

fn directory(variable: &str, fallback: &str) -> Result<PathBuf> {
    if let Some(value) = env::var_os(variable).filter(|s| !s.is_empty()) {
        let path = PathBuf::from(value);
        if path.is_absolute() {
            return Ok(path.join("airstrike"));
        }
        bail!("{variable} must be an absolute path");
    }
    let home =
        env::var_os("HOME").context("Specify an absolute configuration and state directory")?;
    Ok(PathBuf::from(home).join(fallback).join("airstrike"))
}

fn settings(path: Option<PathBuf>) -> Result<PathBuf> {
    match path {
        Some(path) => Ok(std::path::absolute(path)?),
        None => Ok(directory("XDG_CONFIG_HOME", ".config")?.join("server.toml")),
    }
}

fn service_database(config: &Config) -> Result<String> {
    if let Some(url) = &config.database_url {
        return Ok(url.clone());
    }
    env::var("DATABASE_URL").context("Set database_url in server.toml or supply DATABASE_URL")
}

#[tokio::main]
async fn main() -> Result<()> {
    let args = Args::parse();
    match args.command {
        Action::IssueToken { name } => {
            let (file, record) = issue_token(&settings(args.config)?, &name)?;
            eprintln!("Private login token in {}", file.display());
            eprintln!(
                "Review and append the principal to your configuration, then check and restart."
            );
            print!("{record}");
        }
        Action::Serve => {
            let path = settings(args.config)?;
            let config = Config::read(&path)?;
            config.check_paths(&path)?;
            let database = service_database(&config)?;
            instance::serve(&config, &database).await?;
        }
        Action::Migrate => {
            let url = env::var("AIRSTRIKE_MIGRATION_URL")
                .context("Set AIRSTRIKE_MIGRATION_URL for migration only")?;
            Store::migrate_session(instance::lock_database(&url).await?)
                .await
                .context("Could not apply AirStrike migrations")?;
            println!("AirStrike schema is current.");
        }
        Action::Verify { target, history } => {
            let config = Config::read(&settings(args.config)?)?;
            let database = service_database(&config)?;
            let report = verify::installation(&config, &database, target, history).await?;
            println!("{}", serde_json::to_string(&report)?);
        }
        Action::Init { data_dir, web_dir } => {
            let config = settings(args.config)?;
            let data = match data_dir {
                Some(path) => std::path::absolute(path)?,
                None => directory("XDG_STATE_HOME", ".local/state")?,
            };
            let token = initialize(&config, &data, web_dir)?;
            println!(
                "Created {}\nPrivate login token in {}",
                config.display(),
                token.display()
            );
        }
        Action::Check => {
            let path = settings(args.config)?;
            let config = Config::read(&path)?;
            config.check_paths(&path)?;
            let registry = airstrike_server::registry::Registry::new(&config)?;
            config.agents(&registry)?;
            println!(
                "Configuration valid for {} principals and {} Host bindings.",
                config.principals.len(),
                registry.workers.len()
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn operator_arguments_are_unambiguous() {
        Args::command().debug_assert();
        assert!(
            Args::try_parse_from(["airstrike-server", "migrate", "--database", "secret"]).is_err()
        );
        assert!(
            Args::try_parse_from(["airstrike-server", "init", "--config", "server.toml"]).is_ok()
        );
    }
}
