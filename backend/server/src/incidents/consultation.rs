//! A consultation starts with a durable request. Only a receipt matching its
//! evidence digest settles the turn. Interim observations have their own digest.

use super::{advice::Advice, decision};
use airstrike_model::{
    AgentRole, Incident, IncidentAction, IncidentCommand as Action, IncidentEntry,
    IncidentStatus as Status, digest,
};
use airstrike_storage::{Error, Result};
use chrono::{DateTime, TimeDelta, Utc};
use serde_json::Value;
use uuid::Uuid;

pub(super) const DEADLINE: TimeDelta = TimeDelta::minutes(10);

pub(super) fn pending(history: &[IncidentEntry]) -> Option<&IncidentEntry> {
    let request = history.iter().rev().find(|e| {
        e.request_id.is_some() && matches!(e.command, Action::Investigate | Action::Review)
    })?;
    let settled = history.iter().rev().any(|e| {
        e.command == Action::Note
            && e.request_id == request.request_id
            && e.digest == request.digest
    });
    (!settled).then_some(request)
}

/// A previous server may have delivered a turn before losing its receipt.
/// Record uncertainty without repeating that external operation.
pub(super) fn abandon(incident: &mut Incident, id: Uuid, now: DateTime<Utc>) {
    let Some(request) = pending(&incident.actions).filter(|e| e.request_id == Some(id)) else {
        return;
    };
    let revision = request.target_revision;
    let evidence = request.digest.clone();
    if request.command == Action::Investigate && incident.status == Status::Investigating {
        incident.status = Status::Open;
    }
    let note = decision::append(
        incident,
        "AirStrike",
        Action::Note,
        "No completion was recorded for this consultation. Delivery is uncertain. Check the provider before requesting further work.",
        now,
    );
    note.request_id = Some(id);
    note.target_revision = revision;
    note.digest = evidence;
}

pub(super) struct Ticket {
    pub id: Uuid,
    pub role: AgentRole,
    pub revision: i32,
    pub evidence: String,
}

impl Ticket {
    pub fn new(
        incident: &Incident,
        input: &IncidentAction,
        revision: i32,
        evidence: &Value,
    ) -> Self {
        let role = if input.command == Action::Investigate {
            AgentRole::Solver
        } else {
            AgentRole::IncidentReviewer
        };
        Self {
            id: Uuid::now_v7(),
            role,
            revision,
            evidence: digest(&(
                incident.target_id,
                incident.id,
                revision,
                role,
                input.note.trim(),
                evidence,
            )),
        }
    }

    /// Called inside the transaction that appends the initiating user action.
    pub fn reserve(&self, incident: &mut Incident, now: DateTime<Utc>) -> Result<()> {
        let (request, history) = incident
            .actions
            .split_last_mut()
            .ok_or_else(|| Error::Invalid("Missing consultation request.".into()))?;
        if history
            .iter()
            .any(|e| e.request_id.is_some() && e.digest == self.evidence)
        {
            return Err(Error::Conflict("Already investigated this evidence. Add new observations or a distinct hypothesis.".into()));
        }
        if let Some(entry) = pending(history)
            && now - entry.created_at < DEADLINE
        {
            return Err(Error::Conflict(
                "An incident consultation is already in progress.".into(),
            ));
        }
        request.request_id = Some(self.id);
        request.digest.clone_from(&self.evidence);
        if request.note.is_empty() {
            request.note = format!("Requested {} assessment.", self.role);
        }
        Ok(())
    }

    pub fn finish(
        &self,
        incident: &mut Incident,
        accepted_revision: i32,
        actor: &str,
        advice: &Advice,
        now: DateTime<Utc>,
    ) -> Result<()> {
        let request = incident
            .actions
            .iter()
            .rev()
            .find(|e| e.request_id == Some(self.id) && e.digest == self.evidence)
            .filter(|e| e.target_revision == self.revision)
            .ok_or_else(|| Error::Conflict("The consultation request changed.".into()))?;
        if request.command == Action::Note {
            return Ok(());
        }
        let current = incident.revision == accepted_revision && now - request.created_at < DEADLINE;
        let note = if current {
            advice.note.clone()
        } else {
            "The consultation expired or the incident changed. No recommendation was applied."
                .into()
        };
        let latest =
            pending(&incident.actions).is_some_and(|entry| entry.request_id == Some(self.id));
        let entry = decision::append(incident, actor, Action::Note, &note, now);
        entry.request_id = Some(self.id);
        entry.target_revision = self.revision;
        entry.digest.clone_from(&self.evidence);
        if latest && self.role == AgentRole::Solver && incident.status == Status::Investigating {
            if current && let Some(proposal) = &advice.proposal {
                decision::propose(incident, actor, proposal, now, self.revision);
            } else {
                incident.status = Status::Open;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_model::Access;

    fn start() -> (Incident, Ticket, IncidentAction) {
        let mut issue = Incident::default();
        let req = IncidentAction {
            command: Action::Investigate,
            ..Default::default()
        };
        let ticket = Ticket::new(&issue, &req, 1, &Value::Null);
        decision::record(&mut issue, "User", &req, Access::Operator, Utc::now(), 1).unwrap();
        ticket.reserve(&mut issue, Utc::now()).unwrap();
        issue.revision += 1;
        (issue, ticket, req)
    }

    #[test]
    fn duplicates_and_concurrent_provider_turns_are_rejected() {
        let (mut issue, ticket, mut req) = start();
        let now = Utc::now();
        req.revision = issue.revision;
        req.note = "Ownership now confirmed".into();
        let changed = Ticket::new(&issue, &req, 1, &Value::Null);
        let mut concurrent = issue.clone();
        decision::record(&mut concurrent, "User", &req, Access::Operator, now, 1).unwrap();
        assert!(changed.reserve(&mut concurrent, now).is_err());
        let reply = Advice::note("Verify the session.");
        ticket.finish(&mut issue, 1, "solver", &reply, now).unwrap();
        ticket.finish(&mut issue, 1, "solver", &reply, now).unwrap();
        assert_eq!(issue.actions.len(), 2);
        decision::record(&mut issue, "User", &req, Access::Operator, now, 1).unwrap();
        assert!(ticket.reserve(&mut issue, now).is_err());
        changed.reserve(&mut issue, now).unwrap();
    }

    #[test]
    fn an_intermediate_observation_neither_settles_nor_extends_a_request() {
        let (mut issue, ticket, _) = start();
        let now = issue.actions[0].created_at;
        let receipt = decision::append(
            &mut issue,
            "AirStrike",
            Action::Note,
            "Checked attempt.",
            now,
        );
        receipt.request_id = Some(ticket.id);
        receipt.digest = digest(&"checked attempt");
        receipt.target_revision = ticket.revision;
        issue.revision += 1;
        assert_eq!(pending(&issue.actions).unwrap().created_at, now);
        ticket
            .finish(
                &mut issue,
                2,
                "solver",
                &Advice::note("too late"),
                now + DEADLINE,
            )
            .unwrap();
        assert!(pending(&issue.actions).is_none());
        assert_eq!(issue.status, Status::Open);
        assert!(!issue.actions.last().unwrap().note.contains("too late"));
    }

    #[test]
    fn stale_suggestions_can_never_override_an_owner_decision() {
        let (mut issue, ticket, _) = start();
        issue.revision += 1;
        issue.status = Status::Resolved;
        let advice = Advice {
            note: "Investigating".into(),
            proposal: Some("Change the Host".into()),
            inspect_attempt: None,
        };
        ticket
            .finish(&mut issue, 1, "solver", &advice, Utc::now())
            .unwrap();
        assert_eq!(issue.status, Status::Resolved);
        assert!(issue.proposal.is_empty());
        assert!(issue.actions.last().unwrap().note.contains("changed"));
    }

    #[test]
    fn orphan_reconciliation_is_idempotent_and_never_reopens_a_decision() {
        let (mut issue, ticket, _) = start();
        let now = Utc::now();
        let mut resolved = issue.clone();
        resolved.status = Status::Resolved;
        abandon(&mut resolved, ticket.id, now);
        assert_eq!(resolved.status, Status::Resolved);
        abandon(&mut issue, Uuid::now_v7(), now);
        assert!(pending(&issue.actions).is_some());
        abandon(&mut issue, ticket.id, now);
        assert_eq!(issue.status, Status::Open);
        assert!(pending(&issue.actions).is_none());
        let settled = issue.clone();
        abandon(&mut issue, ticket.id, now);
        ticket
            .finish(&mut issue, 1, "solver", &Advice::note("late"), now)
            .unwrap();
        assert_eq!(issue, settled);
    }

    #[test]
    fn late_receipts_do_not_clear_a_newer_request() {
        let (mut issue, earlier, mut req) = start();
        let now = Utc::now() + DEADLINE;
        req.revision = issue.revision;
        req.note = "new deployment".into();
        let fresh = Ticket::new(&issue, &req, 1, &Value::Null);
        decision::record(&mut issue, "User", &req, Access::Operator, now, 1).unwrap();
        fresh.reserve(&mut issue, now).unwrap();
        issue.revision += 1;
        earlier
            .finish(&mut issue, 1, "solver", &Advice::note("late"), now)
            .unwrap();
        req.revision = issue.revision;
        req.note = "another deployment".into();
        let third = Ticket::new(&issue, &req, 1, &Value::Null);
        decision::record(&mut issue, "User", &req, Access::Operator, now, 1).unwrap();
        assert!(third.reserve(&mut issue, now).is_err());
    }

    #[test]
    fn a_current_solver_proposal_always_requires_an_independent_decision() {
        let (mut issue, ticket, _) = start();
        let advice = Advice {
            note: "Check worker identity".into(),
            proposal: Some("Inspect the environment.".into()),
            inspect_attempt: None,
        };
        ticket
            .finish(&mut issue, 1, "solver", &advice, Utc::now())
            .unwrap();
        assert_eq!(issue.status, Status::AwaitingApproval);
        assert!(issue.resolution.is_empty());
        assert!(issue.actions.iter().all(|a| a.command != Action::Approve));
    }
}
