//! Collect immutable evidence before queueing a consultation. The change
//! detector excludes prior model replies so they cannot trigger a feedback loop.

use super::{
    consultation::Ticket,
    diagnostics::{diagnosis, excerpt, receipts},
    feasibility, review,
};
use airstrike_model::{Incident, IncidentAction, IncidentCommand as Action};
use airstrike_storage::{Result, Scope};
use serde_json::{Value, json};

pub(super) struct Context {
    pub ticket: Ticket,
    pub summary: String,
    pub prompt: Value,
}

impl Context {
    pub async fn prepare(
        scope: &Scope,
        incident: &Incident,
        input: &IncidentAction,
        revision: i32,
    ) -> Result<Option<Self>> {
        if !matches!(input.command, Action::Investigate | Action::Review) {
            return Ok(None);
        }
        let run = scope.run(incident.run_id).await?;
        let logs = scope
            .executor_events(incident.run_id, incident.job_id, None, 0, 16)
            .await?;
        let mut evidence = receipts(incident, &run, &logs)?;
        let mut summary = diagnosis(incident, &run)?;
        if input.command == Action::Review {
            let (impact, recurrence) = review::evidence(
                incident,
                &run,
                &scope.incidents().await?,
                &scope.runs().await?,
            )?;
            summary.push('\n');
            summary.push_str(&impact);
            summary.push('\n');
            summary.push_str(&feasibility::explain(incident, &run, revision));
            evidence["recurrence"] = recurrence;
        }
        Ok(Some(Self::build(
            incident, input, revision, summary, evidence,
        )))
    }

    fn build(
        incident: &Incident,
        input: &IncidentAction,
        revision: i32,
        summary: String,
        mut evidence: Value,
    ) -> Self {
        let notes: Vec<_> = incident
            .actions
            .iter()
            .rev()
            .filter(|a| a.request_id.is_none())
            .take(12)
            .map(|a| {
                json!({
                    "command": a.command, "note": excerpt(&a.note, 1024),
                })
            })
            .collect();
        evidence["recent_decisions"] = notes.into();
        evidence["resolution"] = excerpt(&incident.resolution, 2048).into();
        let ticket = Ticket::new(incident, input, revision, &evidence);
        let assessments: Vec<_> = incident
            .actions
            .iter()
            .rev()
            .filter(|a| a.request_id.is_some() && a.command == Action::Note)
            .take(4)
            .map(|a| excerpt(&a.note, 1024))
            .collect();
        let prompt = json!({
            "incident": incident.id, "title": excerpt(&incident.title, 256),
            "detail": excerpt(&incident.detail, 2048),
            "summary": summary, "evidence": evidence,
            "prior_assessments": assessments,
            "operator_context": input.note,
        });
        Self {
            ticket,
            summary,
            prompt,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_model::IncidentEntry;
    use uuid::Uuid;

    #[test]
    fn agent_notes_are_context_and_do_not_count_as_new_evidence() {
        let mut incident = Incident::default();
        let context = |issue: &Incident| {
            Context::build(
                issue,
                &IncidentAction {
                    command: Action::Investigate,
                    ..Default::default()
                },
                1,
                String::new(),
                json!({}),
            )
        };
        let initial = context(&incident);
        incident.actions.push(IncidentEntry {
            request_id: Some(Uuid::now_v7()),
            note: "Suspect missing receipt".into(),
            ..Default::default()
        });
        let after = context(&incident);
        assert_eq!(initial.ticket.evidence, after.ticket.evidence);
        assert_ne!(initial.prompt, after.prompt);
        incident.actions.push(IncidentEntry {
            note: "Confirmed replacement Host.\nBearer sensitive".into(),
            ..Default::default()
        });
        let revised = context(&incident);
        assert_ne!(after.ticket.evidence, revised.ticket.evidence);
        assert!(!revised.prompt.to_string().contains("sensitive"));
    }
}
