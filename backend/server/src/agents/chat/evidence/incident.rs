//! Only a selected incident receives an extra lookup. Free-form proposals,
//! diagnostic details, and private notes stay in the incident inspector.

use super::excerpt;
use airstrike_model::{ChatView, Incident};
use airstrike_storage::{Error, Result};
use serde_json::{Value, json};

pub(super) fn resolve(view: &ChatView, incident: &Incident) -> Result<(ChatView, Value)> {
    if view.target_id != incident.target_id
        || view.key.parse().ok() != Some(incident.id)
        || view.run_id.is_some_and(|id| id != incident.run_id)
        || view.job_id.is_some_and(|id| Some(id) != incident.job_id)
    {
        return Err(Error::NotFound);
    }
    let focus = ChatView {
        run_id: Some(incident.run_id),
        job_id: incident.job_id,
        ..view.clone()
    };
    let actions: Vec<_> = incident
        .actions
        .iter()
        .rev()
        .take(8)
        .map(|entry| json!({"command":entry.command,"created_at":entry.created_at}))
        .collect();
    let summary = json!({
        "id":incident.id, "revision":incident.revision, "title":excerpt(&incident.title),
        "status":incident.status, "run_id":incident.run_id, "job_id":incident.job_id,
        "updated_at":incident.updated_at, "has_proposal":!incident.proposal.is_empty(),
        "has_resolution":!incident.resolution.is_empty(),
        "total_actions":incident.actions.len(), "recent_actions":actions,
    });
    Ok((focus, summary))
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_model::{IncidentCommand, IncidentEntry};
    use uuid::Uuid;

    fn example() -> (ChatView, Incident) {
        let mut incident = Incident {
            id: Uuid::now_v7(),
            target_id: Uuid::now_v7(),
            run_id: Uuid::now_v7(),
            job_id: Some(Uuid::now_v7()),
            title: "Execution stopped. Bearer private".into(),
            detail: "private details".into(),
            proposal: "private proposal".into(),
            actions: vec![
                IncidentEntry {
                    note: "private note".into(),
                    ..Default::default()
                };
                10
            ],
            ..Default::default()
        };
        incident.actions.last_mut().unwrap().command = IncidentCommand::Investigate;
        let view = ChatView {
            target_id: incident.target_id,
            kind: "incident".into(),
            key: incident.id.to_string(),
            ..Default::default()
        };
        (view, incident)
    }

    #[test]
    fn incident_keys_resolve_to_the_saved_job_and_a_bounded_action_history() {
        let (view, incident) = example();
        let (focus, summary) = resolve(&view, &incident).unwrap();
        assert_eq!(focus.run_id, Some(incident.run_id));
        assert_eq!(focus.job_id, incident.job_id);
        assert_eq!(summary["total_actions"], 10);
        assert_eq!(summary["recent_actions"].as_array().unwrap().len(), 8);
        assert_eq!(summary["recent_actions"][0]["command"], "investigate");
        assert_eq!(summary["has_proposal"], true);
        assert!(!summary.to_string().contains("private"));
    }

    #[test]
    fn conflicting_incident_ids_cannot_retarget_a_reference() {
        let (mut view, incident) = example();
        let other = Uuid::now_v7();
        view.target_id = other;
        assert!(resolve(&view, &incident).is_err());
        view.target_id = incident.target_id;
        view.job_id = Some(other);
        assert!(resolve(&view, &incident).is_err());
        view.job_id = incident.job_id;
        view.run_id = Some(other);
        assert!(resolve(&view, &incident).is_err());
        view.run_id = Some(incident.run_id);
        view.key = other.to_string();
        assert!(resolve(&view, &incident).is_err());
    }
}
