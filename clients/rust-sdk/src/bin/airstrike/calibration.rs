use super::{emit, input_json};
use airstrike_sdk::{Client, model::ReferenceInput};
use anyhow::Result;
use clap::{Args, Subcommand, builder::NonEmptyStringValueParser};
use std::path::PathBuf;
use uuid::Uuid;

#[derive(Args)]
pub struct CalibrationArgs {
    target: Uuid,
    run: Uuid,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Read up to 100 human references for one Assertion and trial, newest first.
    History {
        /// Assertion key from the frozen assessment.checks entry.
        #[arg(value_parser=NonEmptyStringValueParser::new())]
        key: String,
        trial_id: Uuid,
    },
    /// Append a human reference or correction from a JSON file or stdin.
    ///
    /// Pin assessment_digest, key, trial_id and attempt_id from the reviewed
    /// provisional Assertion. Choose pass, fail or inconclusive for verdict and
    /// explain your decision in reason (up to 1024 UTF-8 bytes). For corrections,
    /// set previous_id to the current reference ID. Requires operator or owner
    /// access on an active Target.
    Record {
        /// ReferenceInput JSON file, or - for stdin.
        file: PathBuf,
    },
}

impl CalibrationArgs {
    pub async fn execute(self, client: &Client) -> Result<()> {
        let Self {
            target,
            run,
            command,
        } = self;
        match command {
            None => emit(&client.calibration(target, run).await?),
            Some(Command::History { key, trial_id }) => emit(
                &client
                    .calibration_history(target, run, &key, trial_id)
                    .await?,
            ),
            Some(Command::Record { file }) => {
                let input: ReferenceInput = input_json(
                    &file,
                    &[
                        "assessment_digest",
                        "key",
                        "trial_id",
                        "attempt_id",
                        "verdict",
                        "reason",
                    ],
                )?;
                emit(&client.record_reference(target, run, &input).await?)
            }
        }
    }
}
