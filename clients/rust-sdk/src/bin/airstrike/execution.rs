use super::{emit, input_json};
use airstrike_sdk::{Client, ReportFormat, display_text, model::*, save_export};
use anyhow::{Result, ensure};
use clap::{Args, Subcommand, builder::NonEmptyStringValueParser};
use std::{
    io::{self, IsTerminal, Write},
    path::PathBuf,
    time::Duration,
};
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
    Runs {
        target: Uuid,
        /// Fetch 1 to 200 summaries. Defaults to 50 with --before.
        #[arg(long, value_parser=clap::value_parser!(u16).range(1..=200))]
        limit: Option<u16>,
        /// Continue strictly before this Target's run ID from the previous page.
        #[arg(long)]
        before: Option<Uuid>,
        /// List only open runs across all pages.
        #[arg(long, conflicts_with_all=["limit", "before"])]
        open: bool,
    },
    /// Fetch a frozen run with Jobs, observations and assessment.
    Run {
        target: Uuid,
        run: Uuid,
        /// Wait until the run reaches a terminal state.
        #[arg(long)]
        wait: bool,
        /// Wait and exit 5 unless the run finished with a non-provisional pass.
        #[arg(long)]
        check: bool,
        /// Accept a passing verdict with provisional Judge decisions for this check.
        #[arg(long, requires = "check")]
        allow_provisional: bool,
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
    /// Fetch a report on demand. Print to stdout or export to a new file.
    Report {
        target: Uuid,
        run: Uuid,
        #[arg(long, value_enum, default_value = "text")]
        format: ReportFormat,
        #[arg(short, long, value_name = "FILE")]
        output: Option<PathBuf>,
    },
    /// Save binary evidence to a new file. Existing paths are never overwritten.
    Artifact {
        target: Uuid,
        run: Uuid,
        artifact: Uuid,
        #[arg(short, long, value_name = "FILE")]
        output: PathBuf,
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
    /// Intersect this Campaign with the Host and any other selected filters.
    #[arg(long,value_parser=NonEmptyStringValueParser::new())]
    campaign: Option<String>,
    /// Include only the requirements ticked in this Spec Matrix.
    #[arg(long,value_name="KEY",value_parser=NonEmptyStringValueParser::new())]
    matrix: Option<String>,
    /// Include a Test Case by key. Repeat to select several.
    #[arg(long="case",value_name="KEY",value_parser=NonEmptyStringValueParser::new())]
    cases: Vec<String>,
    /// Include an Expected Behavior by key. Repeat to select several.
    #[arg(long="behavior",value_name="KEY",value_parser=NonEmptyStringValueParser::new())]
    behaviors: Vec<String>,
    /// Filter Configurations by Parameter. Repeat to allow more values.
    #[arg(long,value_name="PARAMETER=VALUE",value_parser=parse_filter)]
    when: Vec<(String, String)>,
    /// exhaustive, pairwise, boundary, regression, risk or change.
    #[arg(long,value_parser=parse_policy)]
    policy: Option<Coverage>,
    /// Seed for reproducible coverage selection.
    #[arg(long)]
    seed: Option<u32>,
    /// One-based slice of the filtered configuration grid. Incompatible with pairwise.
    #[arg(long, value_name="NUMBER", requires="slice_rows", value_parser=clap::value_parser!(u32).range(1..))]
    slice: Option<u32>,
    /// Configuration rows per slice, from 1 to 16384.
    #[arg(long, value_name="ROWS", requires="slice", value_parser=clap::value_parser!(u32).range(1..=16384))]
    slice_rows: Option<u32>,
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
            matrix: selection.matrix,
            cases: selection.cases,
            behaviors: selection.behaviors,
            when,
            policy: selection.policy,
            seed: selection.seed.unwrap_or_default(),
            slice: selection
                .slice
                .zip(selection.slice_rows)
                .map(|(number, rows)| ConfigurationSlice { number, rows }),
        }
    }
}

fn check_slice(scope: &LaunchScope) -> Result<()> {
    if let Some(slice) = &scope.slice {
        // Saved plans enter through JSON and bypass the CLI argument ranges.
        ensure!(
            slice.number > 0 && (1..=16384).contains(&slice.rows),
            "configuration slices start at 1 and contain 1 to 16384 rows"
        );
        ensure!(
            scope.policy != Some(Coverage::Pairwise),
            "pairwise coverage needs the whole grid. Remove the slice or select a different policy"
        );
    }
    Ok(())
}

pub(super) fn parse_filter(input: &str) -> Result<(String, String), &'static str> {
    input
        .split_once('=')
        .filter(|(dimension, value)| !dimension.is_empty() && !value.is_empty())
        .map(|(dimension, value)| (dimension.to_string(), value.to_string()))
        .ok_or("expected PARAMETER=VALUE")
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
pub enum Unsuccessful {
    #[error("the run did not finish with a passing verdict")]
    Verdict,
    #[error(
        "the passing verdict includes provisional Judge decisions. Review assessment.checks where provisional is true. To accept them explicitly, use --check --allow-provisional"
    )]
    Provisional,
}

fn check_run(run: &Run, allow_provisional: bool) -> Result<(), Unsuccessful> {
    let passed = run.status == State::Finished && run.assessment.verdict == Verdict::Pass;
    // Only the current assessment determines the gate. A superseded attempt
    // can still carry provisional grades in its historical observations.
    if run.assessment.checks.iter().any(|check| check.provisional) {
        if passed && !allow_provisional {
            return Err(Unsuccessful::Provisional);
        }
        eprintln!(
            "airstrike: provisional Judge decisions remain. Review assessment.checks where provisional is true."
        );
    }
    if !passed {
        return Err(Unsuccessful::Verdict);
    }
    Ok(())
}

impl Execution {
    pub async fn execute(self, client: &Client) -> Result<()> {
        match self {
            Self::Preview { target, selection } => {
                let scope = selection.into();
                check_slice(&scope)?;
                emit(&client.preview(target, &scope).await?)
            }
            Self::Start {
                target,
                selection,
                digest,
                plan,
            } => {
                let body = if let Some(path) = plan {
                    let plan: Plan = input_json(&path, &["target_id", "scope", "digest"])?;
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
                check_slice(&body.scope)?;
                emit(&client.start_run(target, &body).await?)
            }
            Self::Runs {
                target,
                limit,
                before,
                open,
            } => {
                let summaries = if open {
                    client.open_runs(target).await?
                } else if limit.is_some() || before.is_some() {
                    client
                        .runs_page(target, limit.unwrap_or(50), before)
                        .await?
                } else {
                    client.runs(target).await?
                };
                emit(&summaries)
            }
            Self::Run {
                target,
                run,
                wait,
                check,
                allow_provisional,
            } => {
                let result = read_run(client, target, run, wait || check).await?;
                // An early downstream exit (e.g. head) must not mask a
                // failed CI gate when writing the full assessment.
                let printed = emit(&result);
                if check {
                    check_run(&result, allow_provisional)?;
                }
                printed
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
            Self::Report {
                target,
                run,
                format,
                output,
            } => {
                let report = client.report(target, run, format).await?;
                if let Some(path) = output {
                    save_export(path, report.as_bytes())?;
                } else if io::stdout().is_terminal() {
                    let text = display_text(&report);
                    let mut stdout = io::stdout().lock();
                    stdout.write_all(text.as_bytes())?;
                    if !text.ends_with('\n') {
                        writeln!(stdout)?;
                    }
                } else {
                    io::stdout().lock().write_all(report.as_bytes())?;
                }
                Ok(())
            }
            Self::Artifact {
                target,
                run,
                artifact,
                output,
            } => {
                let bytes = client.artifact(target, run, artifact).await?;
                save_export(output, &bytes)?;
                Ok(())
            }
            Self::Replay { target, run } => emit(&client.replay(target, run).await?),
        }
    }
}

async fn read_run(client: &Client, target: Uuid, run: Uuid, wait: bool) -> Result<Run> {
    loop {
        // Avoid transferring evidence or unrelated runs while waiting.
        if !wait || client.run_summary(target, run).await?.status.terminal() {
            let snapshot = client.run(target, run).await?;
            if !wait || snapshot.status.terminal() {
                return Ok(snapshot);
            }
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}
