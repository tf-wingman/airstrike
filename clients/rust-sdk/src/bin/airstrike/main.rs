use airstrike_sdk::{Client, DEFAULT_URL, Error, display_text, model::*, token_from_env};
use anyhow::{Context, Result, anyhow, ensure};
use clap::{Parser, Subcommand};
use serde::{Serialize, de::DeserializeOwned};
use std::{
    fs::File,
    io::{self, IsTerminal, Read, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};
use uuid::Uuid;

mod administration;
mod agents;
mod calibration;
mod execution;
mod matrix;
mod streams;

#[derive(Parser)]
#[command(
    name = "airstrike",
    version,
    about = "Operate AirStrike Targets from the command line",
    after_help = "Set AIRSTRIKE_TOKEN_FILE or AIRSTRIKE_TOKEN to authenticate. Use - as an input file for stdin."
)]
struct Cli {
    /// Server base URL, excluding the API version.
    #[arg(long, global=true, env="AIRSTRIKE_URL", hide_env_values=true, default_value=DEFAULT_URL)]
    url: String,
    /// Idempotency key for one write or its exact replay.
    #[arg(long, global = true)]
    request_key: Option<Uuid>,
    #[command(subcommand)]
    command: Action,
}

#[derive(Subcommand)]
enum Action {
    /// Show the authenticated operator.
    Me,
    /// Inspect built-in Program roles and defaults.
    Catalog,
    /// List visible Targets.
    Targets,
    /// Create an independent Target.
    Create {
        name: String,
        #[arg(long, default_value = "")]
        description: String,
        /// Source label. Operators configure access to project files separately.
        #[arg(long, default_value = "")]
        source: String,
        /// Revision or build label for this Target.
        #[arg(long, default_value = "")]
        source_revision: String,
    },
    /// Read the current Target metadata, revision and definition.
    Target { target: Uuid },
    /// Replace metadata from a complete UpdateTarget JSON file, including revision.
    Update { target: Uuid, file: PathBuf },
    /// Export the current definition or a saved revision as JSON.
    Definition {
        target: Uuid,
        #[arg(long)]
        revision: Option<i32>,
    },
    /// Replace the whole working definition with a Definition JSON file.
    ///
    /// Omitted collections become empty. For a local Echo tour, import
    /// examples/document-checks.json into a fresh Target with --keep-agents.
    /// Use - as the input file to read JSON from stdin.
    Import {
        target: Uuid,
        file: PathBuf,
        /// Revision used to prepare the edit.
        #[arg(long)]
        revision: i32,
        #[arg(long)]
        reason: String,
        /// Preserve Agents from the base revision and append any new Agent keys.
        #[arg(long)]
        keep_agents: bool,
    },
    /// List saved revision metadata for a Target.
    Revisions { target: Uuid },
    /// List named Spec Matrices or inspect a working or frozen table.
    Matrix(matrix::MatrixArgs),
    /// List Host bindings permitted by the operator.
    Bindings { target: Uuid },
    /// Verify the named Host in its Target.
    Probe { target: Uuid, host: String },
    #[command(flatten)]
    Execution(execution::Execution),
    /// Compare provisional Judge decisions with human references on a terminal run.
    ///
    /// With no subcommand, return agreement counts and the current references.
    /// Calibration makes no model calls and leaves the frozen verdict unchanged.
    Calibration(calibration::CalibrationArgs),
    #[command(flatten)]
    Streams(streams::Streams),
    #[command(flatten)]
    Agents(agents::Agents),
    #[command(flatten)]
    Administration(administration::Administration),
}

impl Action {
    async fn execute(self, client: &Client) -> Result<()> {
        match self {
            Self::Execution(action) => action.execute(client).await,
            Self::Calibration(action) => action.execute(client).await,
            Self::Matrix(action) => action.execute(client).await,
            Self::Streams(action) => action.execute(client).await,
            Self::Agents(action) => action.execute(client).await,
            Self::Administration(action) => action.execute(client).await,
            Self::Me => emit(&client.me().await?),
            Self::Catalog => emit(&client.catalog().await?),
            Self::Targets => emit(&client.targets().await?),
            Self::Create {
                name,
                description,
                source,
                source_revision,
            } => {
                let body = CreateTarget {
                    name,
                    description,
                    source,
                    source_revision,
                };
                emit(&client.create_target(&body).await?)
            }
            Self::Target { target } => emit(&client.target(target).await?),
            Self::Update { target, file } => {
                let body = input_json(
                    &file,
                    &[
                        "name",
                        "revision",
                        "source",
                        "source_revision",
                        "description",
                        "archived",
                    ],
                )?;
                emit(&client.update_target(target, &body).await?)
            }
            Self::Definition { target, revision } => match revision {
                Some(version) => emit(&client.revision(target, version).await?),
                None => emit(&client.target(target).await?.definition),
            },
            Self::Import {
                target,
                file,
                revision,
                reason,
                keep_agents,
            } => {
                let mut definition: Definition = input_json(&file, &[])?;
                if keep_agents {
                    // Use the immutable base so a replay can reconstruct this
                    // request even if the original save already advanced head.
                    let mut agents = client.revision(target, revision).await?.agents;
                    let existing: std::collections::HashSet<_> =
                        agents.iter().map(|agent| agent.key.as_str()).collect();
                    definition
                        .agents
                        .retain(|agent| !existing.contains(agent.key.as_str()));
                    agents.append(&mut definition.agents);
                    definition.agents = agents;
                }
                let body = SaveDefinition {
                    revision,
                    definition,
                    reason,
                };
                emit(&client.save_definition(target, &body).await?)
            }
            Self::Revisions { target } => emit(&client.revisions(target).await?),
            Self::Bindings { target } => emit(&client.bindings(target).await?),
            Self::Probe { target, host } => {
                emit(&client.probe(target, &ProbeRequest { host }).await?)
            }
        }
    }
}

fn input_text(path: &Path) -> Result<String> {
    let source: Box<dyn Read> = if path == Path::new("-") {
        Box::new(io::stdin().lock())
    } else {
        Box::new(File::open(path).context("cannot open input file")?)
    };
    const LIMIT: u64 = 64 * 1024 * 1024;
    let mut text = String::new();
    let size = source
        .take(LIMIT + 1)
        .read_to_string(&mut text)
        .context("cannot read UTF-8 input")?;
    ensure!(size as u64 <= LIMIT, "input exceeds 64 MiB");
    Ok(text)
}

fn input_json<T: DeserializeOwned>(path: &Path, required: &[&str]) -> Result<T> {
    let text = input_text(path)?;
    // Match API ingress before a typed map can collapse duplicate keys or
    // a defaulted record can interpret an empty array as an empty object.
    let document = strict_json(&text).map_err(|error| {
        let reason = if error.is_data() {
            "duplicate JSON object key"
        } else {
            "invalid JSON"
        };
        anyhow!(
            "{reason} at line {}, column {}",
            error.line(),
            error.column()
        )
    })?;
    ensure!(document.is_object(), "expected a JSON object");
    for &field in required {
        ensure!(document.get(field).is_some(), "missing field '{field}'");
    }
    if let Some(scope) = document.get("scope") {
        ensure!(scope.is_object(), "expected scope to be a JSON object");
        if let Some(slice) = scope.get("slice") {
            ensure!(
                slice.is_null() || slice.is_object(),
                "expected scope.slice to be a JSON object or null"
            );
        }
    }
    // Decode the original text for precise schema error locations. Keep
    // input contents out of diagnostics.
    drop(document);
    serde_json::from_str(&text).map_err(|error| {
        anyhow!(
            "invalid input JSON or unexpected field at line {}, column {}",
            error.line(),
            error.column()
        )
    })
}

fn emit(value: &impl Serialize) -> Result<()> {
    let stdout = io::stdout();
    let text = if stdout.is_terminal() {
        display_text(&serde_json::to_string_pretty(value)?)
    } else {
        serde_json::to_string(value)?
    };
    writeln!(stdout.lock(), "{text}")?;
    Ok(())
}

async fn run(cli: Cli) -> Result<()> {
    let mut client = Client::new(&cli.url, &token_from_env()?)?;
    if let Some(key) = cli.request_key {
        client = client.with_key(key);
    }
    cli.command.execute(&client).await
}

fn failure(error: anyhow::Error) -> ExitCode {
    if error
        .downcast_ref::<io::Error>()
        .is_some_and(|e| e.kind() == io::ErrorKind::BrokenPipe)
    {
        return ExitCode::SUCCESS;
    }
    eprintln!("airstrike: {}", display_text(&error.to_string()));
    if let Some(error) = error.downcast_ref::<Error>() {
        if error.is_uncertain()
            && let Some(key) = error.request_key()
        {
            eprintln!(
                "Delivery uncertain. Inspect current state first. Replay only the exact request with --request-key {key}."
            );
            return ExitCode::from(3);
        }
        if error.is_conflict() {
            return ExitCode::from(4);
        }
    }
    if error.is::<execution::Unsuccessful>() {
        return ExitCode::from(5);
    }
    ExitCode::FAILURE
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    match run(Cli::parse()).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => failure(error),
    }
}
