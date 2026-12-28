use super::emit;
use airstrike_sdk::Client;
use anyhow::Result;
use clap::{Args, Subcommand, builder::NonEmptyStringValueParser};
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
    /// Read the latest 100 human references for one check and trial, newest first.
    History {
        /// Check key from the frozen assessment.
        #[arg(value_parser=NonEmptyStringValueParser::new())]
        key: String,
        trial_id: Uuid,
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
        }
    }
}
