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
    /// Ordinary chat is read-only. Prefix a request with /review for analysis,
    /// /discover to save inferred additions or /edit for changes. Agent roles
    /// restrict actions. Use /approve action KEY, /approve behavior KEY or
    /// /approve case KEY with the Coordinator to approve a definition.
    ///
    /// /run authorizes one launch. /iterate accepts an optional goal. The
    /// Coordinator runs a scope and waits for final evidence. It can then add
    /// deterministic checks and repeat the same steps once. Only use fixtures
    /// safe to repeat.
    /// Interrupt stops iteration. Control accepted jobs separately. Request
    /// a summary explicitly with /review.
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
