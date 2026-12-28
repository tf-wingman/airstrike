use super::{emit, input_text};
use airstrike_sdk::{Client, model::*};
use anyhow::{Result, ensure};
use clap::Subcommand;
use std::path::PathBuf;
use uuid::Uuid;

#[derive(Subcommand)]
pub enum Administration {
    /// List principals with explicit access to this Target.
    Members { target: Uuid },
    /// Set or remove one principal's access. Requires Target ownership.
    Member {
        target: Uuid,
        principal: Uuid,
        /// viewer, operator, owner or remove.
        #[arg(value_parser=parse_membership)]
        access: ChangeMembership,
    },
    /// Read Target incidents, proposals and decision history.
    Incidents { target: Uuid },
    /// Record a decision against the reviewed incident revision.
    ///
    /// Investigate and review can invoke Agents. Approval authorizes the
    /// exact proposed action. Resolution can release a quarantined resource.
    Incident {
        target: Uuid,
        incident: Uuid,
        /// note, investigate, propose, approve, deny, resolve, dismiss or review.
        #[arg(value_parser=parse_incident_command)]
        command: IncidentCommand,
        #[arg(long)]
        revision: i32,
        /// UTF-8 file containing the note, or - for stdin.
        #[arg(long, value_name = "FILE")]
        note_file: Option<PathBuf>,
        /// Confirm independent verification before resolving the incident.
        #[arg(long)]
        confirm_resolution: bool,
    },
}

fn parse_membership(input: &str) -> Result<ChangeMembership, &'static str> {
    let access = if input == "remove" {
        None
    } else {
        Some(
            Access::ALL
                .iter()
                .copied()
                .find(|value| value.to_string() == input)
                .ok_or("expected viewer, operator, owner or remove")?,
        )
    };
    Ok(ChangeMembership { access })
}

fn parse_incident_command(input: &str) -> Result<IncidentCommand, &'static str> {
    IncidentCommand::ALL
        .iter()
        .copied()
        .find(|value| value.to_string() == input)
        .ok_or("unknown incident command")
}

impl Administration {
    pub async fn execute(self, client: &Client) -> Result<()> {
        match self {
            Self::Members { target } => emit(&client.members(target).await?),
            Self::Member {
                target,
                principal,
                access,
            } => emit(&client.change_membership(target, principal, &access).await?),
            Self::Incidents { target } => emit(&client.incidents(target).await?),
            Self::Incident {
                target,
                incident,
                command,
                revision,
                note_file,
                confirm_resolution,
            } => {
                ensure!(
                    command != IncidentCommand::Resolve || confirm_resolution,
                    "verify the fix independently and use --confirm-resolution to resolve this incident"
                );
                let note = note_file
                    .as_deref()
                    .map(input_text)
                    .transpose()?
                    .unwrap_or_default();
                if matches!(
                    command,
                    IncidentCommand::Note
                        | IncidentCommand::Propose
                        | IncidentCommand::Resolve
                        | IncidentCommand::Dismiss
                ) {
                    ensure!(
                        !note.trim().is_empty(),
                        "this decision requires a nonempty --note-file"
                    );
                }
                let body = IncidentAction {
                    revision,
                    command,
                    note,
                };
                emit(&client.incident_action(target, incident, &body).await?)
            }
        }
    }
}
