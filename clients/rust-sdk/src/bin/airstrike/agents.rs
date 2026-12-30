use super::{emit, input_text};
use airstrike_sdk::{Client, model::SendMessage};
use anyhow::Result;
use clap::Subcommand;
use std::path::PathBuf;
use uuid::Uuid;

#[derive(Subcommand)]
pub enum Agents {
    /// Inspect provider availability, models and reasoning efforts.
    Models { target: Uuid },
    /// Read chat history for this Target or a specific Agent.
    Messages {
        target: Uuid,
        #[arg(long)]
        agent: Option<String>,
    },
    /// Send one request from a UTF-8 file or - for stdin. Returns the acknowledgment.
    ///
    /// Start with one command. Ordinary chat is read-only. Agent roles apply.
    /// /review REQUEST     Ask for analysis or a summary.
    /// /discover REQUEST   Save inferred additions.
    /// /edit REQUEST       Ask to revise or remove inferred entries.
    /// For example, /edit Remove the obsolete campaign nightly.
    /// Include any reference updates in the same request.
    ///
    /// /approve KIND KEY endorses one entry through the Coordinator without a
    /// model call or activation. Append @REVISION to pin the reviewed version,
    /// for example /approve campaign smoke @12.
    /// Operators and owners can approve operation, expected_behavior or case.
    /// Only Target owners may correct, remove or approve an inferred host
    /// (unbound), resource (disabled), parameter, matrix, campaign (unretired)
    /// or program (inactive Target clone).
    ///
    /// /run REQUEST authorizes one Coordinator launch. /iterate accepts an
    /// optional goal, waits for evidence and may add deterministic assertions and
    /// repeat the steps once. Use repeat-safe fixtures. Interrupt stops
    /// iteration. Use control for accepted jobs.
    #[command(verbatim_doc_comment)]
    Message {
        target: Uuid,
        file: PathBuf,
        #[arg(long, default_value = "coordinator")]
        agent: String,
    },
    /// Request interruption of the named Agent's current turn.
    Interrupt { target: Uuid, agent: String },
}

impl Agents {
    pub async fn execute(self, client: &Client) -> Result<()> {
        match self {
            Self::Models { target } => emit(&client.models(target).await?),
            Self::Messages { target, agent } => {
                emit(&client.messages(target, agent.as_deref()).await?)
            }
            Self::Message {
                target,
                file,
                agent,
            } => {
                let body = SendMessage {
                    agent,
                    content: input_text(&file)?,
                    ..Default::default()
                };
                emit(&client.send_message(target, &body).await?)
            }
            Self::Interrupt { target, agent } => {
                client.interrupt(target, &agent).await?;
                Ok(())
            }
        }
    }
}
