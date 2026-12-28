//! Authorize a transition against the exact incident revision in the write transaction.

use airstrike_model::{
    Access, Incident, IncidentAction, IncidentCommand as Action, IncidentEntry,
    IncidentStatus as Status, digest,
};
use airstrike_storage::{Error, Result};
use chrono::{DateTime, TimeDelta, Utc};

const APPROVAL_WINDOW: TimeDelta = TimeDelta::hours(24);
const NOTE_LIMIT: usize = 8192;

pub(super) fn minimum(command: Action) -> Access {
    match command {
        Action::Approve | Action::Deny | Action::Resolve | Action::Dismiss => Access::Owner,
        _ => Access::Operator,
    }
}

pub(super) fn validate(incident: &Incident, input: &IncidentAction, access: Access) -> Result<()> {
    if access < minimum(input.command) {
        return Err(Error::Forbidden);
    }
    if input.revision != incident.revision {
        return Err(Error::Conflict(
            "Incident changed. Refresh before deciding.".into(),
        ));
    }
    if input.note.len() > NOTE_LIMIT
        || input
            .note
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\t' | '\r' | '\n'))
    {
        return Err(Error::Invalid("Use plain text up to 8 KiB.".into()));
    }
    if matches!(
        input.command,
        Action::Note | Action::Propose | Action::Resolve | Action::Dismiss
    ) && input.note.trim().is_empty()
    {
        return Err(Error::Invalid(
            match input.command {
                Action::Resolve => "Describe how you verified recovery and safe release.",
                Action::Dismiss => "Explain why this incident needs no further action.",
                Action::Propose => {
                    "Specify the requested action, impact, rollback and verification."
                }
                _ => "Enter a note.",
            }
            .into(),
        ));
    }

    let allowed = match input.command {
        Action::Note | Action::Review => true,
        Action::Approve | Action::Deny => incident.status == Status::AwaitingApproval,
        Action::Propose | Action::Investigate => {
            matches!(incident.status, Status::Open | Status::Investigating)
        }
        Action::Resolve | Action::Dismiss => matches!(
            incident.status,
            Status::Open | Status::Investigating | Status::Approved
        ),
    };
    if !allowed {
        return Err(Error::Conflict(format!(
            "Cannot {} an incident marked {}.",
            input.command, incident.status
        )));
    }
    Ok(())
}

fn proposal_id(incident: &Incident, issued: DateTime<Utc>) -> String {
    digest(&(
        incident.target_id,
        incident.id,
        incident.run_id,
        incident.job_id,
        &incident.proposal,
        issued,
    ))
}

/// Proposals are instructions for human review. No approval grants shell
/// access, authorizes a different operation, or releases a quarantine.
pub(super) fn propose(incident: &mut Incident, actor: &str, text: &str, now: DateTime<Utc>) {
    incident.status = Status::AwaitingApproval;
    incident.proposal = text.to_owned();
    append(incident, actor, Action::Propose, text, now);
    let expires = now + APPROVAL_WINDOW;
    append(
        incident,
        "AirStrike",
        Action::Note,
        &format!(
            "Manual proposal {} expires {expires}. Approval records a decision only.",
            proposal_id(incident, now)
        ),
        now,
    );
}

pub(super) fn append(
    incident: &mut Incident,
    actor: &str,
    command: Action,
    note: &str,
    now: DateTime<Utc>,
) {
    incident.actions.push(IncidentEntry {
        actor: actor.into(),
        command,
        note: note.into(),
        created_at: now,
    });
}

pub(super) fn record(
    incident: &mut Incident,
    actor: &str,
    input: &IncidentAction,
    access: Access,
    now: DateTime<Utc>,
) -> Result<()> {
    validate(incident, input, access)?;
    let mut note = input.note.trim().to_owned();
    match input.command {
        Action::Note | Action::Review => {}
        Action::Investigate => incident.status = Status::Investigating,
        Action::Propose => {
            propose(incident, actor, &note, now);
            return Ok(());
        }
        Action::Approve | Action::Deny => {
            let entry = incident
                .actions
                .iter()
                .rev()
                .find(|entry| entry.command == Action::Propose)
                .filter(|entry| !entry.note.is_empty() && entry.note == incident.proposal)
                .ok_or_else(|| {
                    Error::Conflict("The reviewed proposal no longer matches the incident.".into())
                })?;
            let id = proposal_id(incident, entry.created_at);
            if input.command == Action::Approve {
                if now < entry.created_at || now - entry.created_at >= APPROVAL_WINDOW {
                    return Err(Error::Conflict(
                        "This proposal expired. Deny it and request a fresh proposal.".into(),
                    ));
                }
                incident.status = Status::Approved;
            } else {
                incident.status = Status::Open;
                incident.proposal.clear();
            }
            note = format!("Proposal {id}. {note}").trim_end().into();
        }
        Action::Resolve | Action::Dismiss => {
            incident.status = if input.command == Action::Resolve {
                Status::Resolved
            } else {
                Status::Dismissed
            };
            incident.resolution.clone_from(&note);
        }
    }
    append(incident, actor, input.command, &note, now);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(command: Action) -> IncidentAction {
        IncidentAction {
            revision: 1,
            command,
            note: "Confirmed the workspace was released.".into(),
        }
    }

    fn incident() -> Incident {
        Incident {
            revision: 1,
            ..Default::default()
        }
    }

    #[test]
    fn only_owners_can_decide_or_close_and_stale_decisions_have_no_effect() {
        for command in [
            Action::Approve,
            Action::Deny,
            Action::Dismiss,
            Action::Resolve,
        ] {
            let mut item = incident();
            let req = request(command);
            assert!(matches!(
                record(&mut item, "operator", &req, Access::Operator, Utc::now()),
                Err(Error::Forbidden)
            ));
            item.revision += 1;
            assert!(matches!(
                record(&mut item, "owner", &req, Access::Owner, Utc::now()),
                Err(Error::Conflict(_))
            ));
            assert!(item.actions.is_empty());
        }
        assert!(matches!(
            validate(&incident(), &request(Action::Note), Access::Viewer),
            Err(Error::Forbidden)
        ));
    }

    #[test]
    fn approval_identifies_one_unchanged_unexpired_proposal() {
        let mut item = incident();
        let now = Utc::now();
        propose(
            &mut item,
            "solver",
            "Request a new credential from the owner.",
            now,
        );
        let id = proposal_id(&item, now);
        let approve = request(Action::Approve);
        let mut changed = item.clone();
        changed.proposal.push_str(" Also delete the workspace.");
        assert!(record(&mut changed, "owner", &approve, Access::Owner, now).is_err());
        assert!(
            record(
                &mut item,
                "owner",
                &approve,
                Access::Owner,
                now + APPROVAL_WINDOW
            )
            .is_err()
        );
        record(&mut item, "owner", &approve, Access::Owner, now).unwrap();
        assert_eq!(item.status, Status::Approved);
        assert!(item.actions.last().unwrap().note.contains(&id));
        assert!(item.resolution.is_empty());
        assert!(record(&mut item, "owner", &approve, Access::Owner, now).is_err());
    }

    #[test]
    fn denial_keeps_the_original_proposal_in_history() {
        let mut item = incident();
        let now = Utc::now();
        propose(&mut item, "operator", "Rebuild fixture", now);
        record(
            &mut item,
            "owner",
            &request(Action::Deny),
            Access::Owner,
            now + APPROVAL_WINDOW,
        )
        .unwrap();
        assert_eq!(item.status, Status::Open);
        assert!(item.proposal.is_empty());
        assert_eq!(item.actions[0].note, "Rebuild fixture");
    }

    #[test]
    fn verified_resolution_cannot_be_reopened_by_a_review() {
        let mut item = incident();
        let now = Utc::now();
        let mut req = request(Action::Resolve);
        for value in ["   ", "ok\u{1b}", &"a".repeat(NOTE_LIMIT + 1)] {
            req.note = value.into();
            assert!(record(&mut item, "owner", &req, Access::Owner, now).is_err());
        }
        record(
            &mut item,
            "owner",
            &request(Action::Resolve),
            Access::Owner,
            now,
        )
        .unwrap();
        let closed = item.clone();
        record(
            &mut item,
            "operator",
            &request(Action::Review),
            Access::Operator,
            now,
        )
        .unwrap();
        assert_eq!(item.status, Status::Resolved);
        assert_eq!(item.resolution, closed.resolution);
        assert!(item.actions.starts_with(&closed.actions));
        assert!(
            record(
                &mut item,
                "owner",
                &request(Action::Investigate),
                Access::Owner,
                now
            )
            .is_err()
        );
    }
}
