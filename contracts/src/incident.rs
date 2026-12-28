use super::*;
use chrono::{DateTime, Utc};
use uuid::Uuid;

choice!(IncidentStatus {
    Open,
    Investigating,
    AwaitingApproval,
    Approved,
    Resolved,
    Dismissed
});
choice!(IncidentCommand {
    Note,
    Investigate,
    Propose,
    Approve,
    Deny,
    Resolve,
    Dismiss,
    Review
});

record!(Incident {
    id: Uuid, target_id: Uuid, revision: i32, run_id: Uuid, job_id: Option<Uuid>,
    status: IncidentStatus, title: String, detail: String, proposal: String,
    resolution: String, actions: Vec<IncidentEntry>, created_at: DateTime<Utc>, updated_at: DateTime<Utc>
});
record!(IncidentEntry {
    actor: String, command: IncidentCommand, note: String, created_at: DateTime<Utc>,
    digest: String, target_revision: i32, request_id: Option<Uuid>
});
record!(IncidentAction {
    revision: i32,
    command: IncidentCommand,
    note: String
});

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn incident_commands_cannot_replace_evidence_or_impersonate_reviewers() {
        let parse = serde_json::from_str::<IncidentAction>;
        assert!(parse(r#"{"revision":1,"command":"note","note":"Ready"}"#).is_ok());
        assert!(parse(r#"{"actor":"admin","command":"approve"}"#).is_err());
        assert!(parse(r#"{"actions":[],"command":"dismiss"}"#).is_err());
    }
}
