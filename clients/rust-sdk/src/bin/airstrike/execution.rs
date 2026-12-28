use super::{emit, input_json};
use airstrike_sdk::{Client, model::*};
use anyhow::{Result, ensure};
use clap::{Args, Subcommand, builder::NonEmptyStringValueParser};
use std::{path::PathBuf, time::Duration};
use uuid::Uuid;

#[derive(Subcommand)]
pub enum Execution {
    /// Compile a scope for review. Redirect the JSON to a file for start --plan.
    Preview {
        target: Uuid,
        #[command(flatten)]
        selection: Selection,
    },
    /// Dispatch the reviewed scope and digest from a plan or explicit options.
    Start {
        target: Uuid,
        /// Preview JSON for this Target. Includes the selected scope.
        #[arg(long,value_name="FILE",conflicts_with_all=["selectors","digest"])]
        plan: Option<PathBuf>,
        /// Digest from preview. Repeat the exact same scope options.
        #[arg(long, required_unless_present = "plan")]
        digest: Option<String>,
        #[command(flatten)]
        selection: Selection,
    },
    /// List Target run summaries, newest first.
    Runs { target: Uuid },
    /// Fetch a frozen run with Jobs, observations and assessment.
    Run {
        target: Uuid,
        run: Uuid,
        /// Wait until the run reaches a terminal state.
        #[arg(long)]
        wait: bool,
        /// Wait and exit 5 unless the run finished with a passing verdict.
        #[arg(long)]
        check: bool,
    },
    /// Control the entire run or a single Job. Inspect the returned run ID.
    Control {
        target: Uuid,
        run: Uuid,
        /// start, stop, resume, abort, retry or rerun.
        #[arg(value_parser=parse_command)]
        command: CommandKind,
        /// Run revision seen when choosing the command.
        #[arg(long)]
        revision: i32,
        #[arg(long)]
        job: Option<Uuid>,
    },
    /// Reassess frozen evidence without dispatching more work.
    Replay { target: Uuid, run: Uuid },
}

#[derive(Args)]
#[group(id = "selectors", multiple = true)]
pub struct Selection {
    /// Pin the primary test Host.
    #[arg(long,value_parser=NonEmptyStringValueParser::new())]
    host: Option<String>,
    #[arg(long,value_parser=NonEmptyStringValueParser::new())]
    campaign: Option<String>,
    /// Include this case key. Repeat to include more cases.
    #[arg(long="case",value_name="KEY",value_parser=NonEmptyStringValueParser::new())]
    cases: Vec<String>,
    /// Include this behavior key. Repeat to include more behaviors.
    #[arg(long="behavior",value_name="KEY",value_parser=NonEmptyStringValueParser::new())]
    behaviors: Vec<String>,
    /// Restrict configurations. Repeat to allow more values.
    #[arg(long,value_name="DIMENSION=VALUE",value_parser=parse_filter)]
    when: Vec<(String, String)>,
    /// exhaustive, pairwise, boundary, regression, risk or change.
    #[arg(long,value_parser=parse_policy)]
    policy: Option<Coverage>,
    #[arg(long)]
    seed: Option<u32>,
}

impl From<Selection> for LaunchScope {
    fn from(selection: Selection) -> Self {
        let mut when = Filters::new();
        for (dimension, value) in selection.when {
            when.entry(dimension).or_default().push(value);
        }
        Self {
            host: selection.host.unwrap_or_default(),
            campaign: selection.campaign.unwrap_or_default(),
            cases: selection.cases,
            behaviors: selection.behaviors,
            when,
            policy: selection.policy,
            seed: selection.seed.unwrap_or_default(),
        }
    }
}

fn parse_filter(input: &str) -> Result<(String, String), &'static str> {
    input
        .split_once('=')
        .filter(|(dimension, value)| !dimension.is_empty() && !value.is_empty())
        .map(|(dimension, value)| (dimension.to_string(), value.to_string()))
        .ok_or("expected DIMENSION=VALUE")
}

fn parse_policy(input: &str) -> Result<Coverage, &'static str> {
    Coverage::ALL
        .iter()
        .copied()
        .find(|value| value.to_string() == input)
        .ok_or("unknown coverage policy")
}

fn parse_command(input: &str) -> Result<CommandKind, &'static str> {
    CommandKind::ALL
        .iter()
        .copied()
        .find(|value| value.to_string() == input)
        .ok_or("unknown control command")
}

#[derive(Debug, thiserror::Error)]
#[error("the run did not finish with a passing verdict")]
pub struct Unsuccessful;

impl Execution {
    pub async fn execute(self, client: &Client) -> Result<()> {
        match self {
            Self::Preview { target, selection } => {
                emit(&client.preview(target, &selection.into()).await?)
            }
            Self::Start {
                target,
                selection,
                digest,
                plan,
            } => {
                let body = if let Some(path) = plan {
                    let plan: Plan = input_json(&path)?;
                    ensure!(
                        plan.target_id == target,
                        "the plan belongs to a different Target"
                    );
                    StartRun {
                        scope: plan.scope,
                        digest: plan.digest,
                    }
                } else {
                    StartRun {
                        scope: selection.into(),
                        digest: digest.unwrap_or_default(),
                    }
                };
                ensure!(
                    !body.digest.trim().is_empty(),
                    "an accepted preview digest is required"
                );
                emit(&client.start_run(target, &body).await?)
            }
            Self::Runs { target } => emit(&client.runs(target).await?),
            Self::Run {
                target,
                run,
                wait,
                check,
            } => {
                let result = read_run(client, target, run, wait || check).await?;
                emit(&result)?;
                if check
                    && (result.status != State::Finished
                        || result.assessment.verdict != Verdict::Pass)
                {
                    return Err(Unsuccessful.into());
                }
                Ok(())
            }
            Self::Control {
                target,
                run,
                revision,
                job,
                command,
            } => {
                let body = Control {
                    revision,
                    job_id: job,
                    command,
                };
                emit(&client.control(target, run, &body).await?)
            }
            Self::Replay { target, run } => emit(&client.replay(target, run).await?),
        }
    }
}

async fn read_run(client: &Client, target: Uuid, run: Uuid, wait: bool) -> Result<Run> {
    loop {
        // Poll summaries while the run is active. Full evidence can be large.
        let active = wait
            && client
                .runs(target)
                .await?
                .iter()
                .any(|r| r.id == run && !r.status.terminal());
        if !active {
            let snapshot = client.run(target, run).await?;
            if !wait || snapshot.status.terminal() {
                return Ok(snapshot);
            }
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}
