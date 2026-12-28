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

fn proposal_id(incident: &Incident, issued: DateTime<Utc>, revision: i32) -> String {
    digest(&(
        incident.target_id,
        incident.id,
        incident.run_id,
        incident.job_id,
        &incident.proposal,
        issued,
        revision,
    ))
}

fn terms(id: &str, revision: i32, issued: DateTime<Utc>) -> String {
    let expires = issued + APPROVAL_WINDOW;
    format!(
        "Manual proposal {id} for Target revision {revision} expires {expires}. Approval records a decision only."
    )
}

/// Proposals are instructions for human review. No approval grants shell
/// access, authorizes a different operation, or releases a quarantine.
pub(super) fn propose(
    incident: &mut Incident,
    actor: &str,
    text: &str,
    now: DateTime<Utc>,
    revision: i32,
) {
    incident.status = Status::AwaitingApproval;
    incident.proposal = text.to_owned();
    let id = proposal_id(incident, now, revision);
    let entry = append(incident, actor, Action::Propose, text, now);
    entry.target_revision = revision;
    entry.digest = id.clone();
    append(
        incident,
        "AirStrike",
        Action::Note,
        &terms(&id, revision, now),
        now,
    )
    .target_revision = revision;
}

pub(super) fn append<'a>(
    incident: &'a mut Incident,
    actor: &str,
    command: Action,
    note: &str,
    now: DateTime<Utc>,
) -> &'a mut IncidentEntry {
    incident.actions.push(IncidentEntry {
        actor: actor.into(),
        command,
        note: note.into(),
        created_at: now,
        ..Default::default()
    });
    incident.actions.last_mut().expect("just appended")
}

pub(super) fn record(
    incident: &mut Incident,
    actor: &str,
    input: &IncidentAction,
    access: Access,
    now: DateTime<Utc>,
    target_revision: i32,
) -> Result<()> {
    validate(incident, input, access)?;
    let mut note = input.note.trim().to_owned();
    let mut reviewed = String::new();
    match input.command {
        Action::Note | Action::Review => {}
        Action::Investigate => incident.status = Status::Investigating,
        Action::Propose => {
            propose(incident, actor, &note, now, target_revision);
            return Ok(());
        }
        Action::Approve | Action::Deny => {
            let entry = incident
                .actions
                .iter()
                .rev()
                .find(|entry| entry.command == Action::Propose)
                .filter(|entry| !incident.proposal.is_empty() && entry.note == incident.proposal)
                .ok_or_else(|| {
                    Error::Conflict("The reviewed proposal no longer matches the incident.".into())
                })?;
            let issued = entry.created_at;
            reviewed.clone_from(&entry.digest);
            if input.command == Action::Approve {
                if entry.target_revision != target_revision
                    || entry.digest != proposal_id(incident, issued, target_revision)
                {
                    return Err(Error::Conflict("The Target or reviewed scope changed. Deny this proposal and request a fresh one.".into()));
                }
                if now < issued || now - issued >= APPROVAL_WINDOW {
                    return Err(Error::Conflict(
                        "This proposal expired. Deny it and request a fresh proposal.".into(),
                    ));
                }
                incident.status = Status::Approved;
            } else {
                incident.status = Status::Open;
                incident.proposal.clear();
            }
            note = format!("Proposal {reviewed}. {note}").trim_end().into();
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
    let entry = append(incident, actor, input.command, &note, now);
    entry.target_revision = target_revision;
    entry.digest = reviewed;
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
                record(&mut item, "operator", &req, Access::Operator, Utc::now(), 1),
                Err(Error::Forbidden)
            ));
            item.revision += 1;
            assert!(matches!(
                record(&mut item, "owner", &req, Access::Owner, Utc::now(), 1),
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
            1,
        );
        let id = proposal_id(&item, now, 1);
        let approve = request(Action::Approve);
        assert!(record(&mut item, "owner", &approve, Access::Owner, now, 2).is_err());
        let mut changed = item.clone();
        changed.proposal.push_str(" Also delete the workspace.");
        assert!(record(&mut changed, "owner", &approve, Access::Owner, now, 1).is_err());
        changed.actions[0].note.clone_from(&changed.proposal);
        assert!(record(&mut changed, "owner", &approve, Access::Owner, now, 1).is_err());
        item.actions[1].note = "Translated expiry notice".into();
        assert!(
            record(
                &mut item,
                "owner",
                &approve,
                Access::Owner,
                now + APPROVAL_WINDOW,
                1
            )
            .is_err()
        );
        record(&mut item, "owner", &approve, Access::Owner, now, 1).unwrap();
        assert_eq!(item.status, Status::Approved);
        assert!(item.actions.last().unwrap().note.contains(&id));
        assert_eq!(item.actions.last().unwrap().digest, id);
        assert!(item.resolution.is_empty());
        assert!(record(&mut item, "owner", &approve, Access::Owner, now, 1).is_err());
    }

    #[test]
    fn denial_keeps_the_original_proposal_in_history() {
        let mut item = incident();
        let now = Utc::now();
        propose(&mut item, "operator", "Rebuild fixture", now, 1);
        record(
            &mut item,
            "owner",
            &request(Action::Deny),
            Access::Owner,
            now + APPROVAL_WINDOW,
            1,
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
            assert!(record(&mut item, "owner", &req, Access::Owner, now, 1).is_err());
        }
        record(
            &mut item,
            "owner",
            &request(Action::Resolve),
            Access::Owner,
            now,
            1,
        )
        .unwrap();
        let closed = item.clone();
        record(
            &mut item,
            "operator",
            &request(Action::Review),
            Access::Operator,
            now,
            1,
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
                now,
                1
            )
            .is_err()
        );
    }
}
