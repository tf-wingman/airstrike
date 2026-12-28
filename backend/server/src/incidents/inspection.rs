//! One preapproved operation can read the next page of dispatcher evidence.
//! The provider supplies an attempt ID. All scope and cursor values come
//! from the incident and the controller's original evidence sample.

use super::{
    consultation::{DEADLINE, pending},
    context::Context,
    decision,
    diagnostics::excerpt,
};
use airstrike_model::{AgentRole, Incident, IncidentCommand, digest};
use airstrike_storage::{Command, Error, Result, Scope};
use chrono::Utc;
use serde_json::json;
use uuid::Uuid;

pub(super) enum Inspection {
    Collected,
    Stop(&'static str),
}

impl Context {
    pub async fn inspect(
        &mut self,
        scope: &Scope,
        incident: &mut Incident,
        attempt: Uuid,
        hypothesis: &str,
    ) -> Result<Inspection> {
        let evidence = &self.prompt["evidence"];
        let known = evidence["latest_attempts"]
            .as_array()
            .is_some_and(|entries| {
                entries
                    .iter()
                    .any(|entry| entry["attempt"] == json!(attempt))
            });
        if self.ticket.role != AgentRole::Solver
            || incident.target_id != scope.target_id()
            || incident.job_id.is_none()
            || !known
        {
            return Ok(Inspection::Stop(
                "Inspection denied. Choose an attempt from this incident's job.",
            ));
        }
        if evidence["more_executor_events"] != true {
            return Ok(Inspection::Stop(
                "The supplied sample already covers the recorded executor events.",
            ));
        }
        let cursor = evidence["executor_event_sample"]
            .as_array()
            .and_then(|entries| entries.last())
            .and_then(|event| event["sequence"].as_i64())
            .ok_or(Error::NotFound)?;
        let page = scope
            .executor_events(incident.run_id, incident.job_id, Some(attempt), cursor, 16)
            .await?;
        let events: Vec<_> = page
            .entries
            .iter()
            .map(|entry| {
                format!(
                    "#{} {} {}  {}",
                    entry.sequence,
                    entry.observed_at,
                    entry.step_key,
                    excerpt(&entry.message, 256)
                )
            })
            .collect();
        if events.is_empty() {
            return Ok(Inspection::Stop(
                "No additional executor events for this attempt.",
            ));
        }
        let proof = digest(&(attempt, &events));
        if incident.actions.iter().any(|entry| entry.digest == proof) {
            return Ok(Inspection::Stop(
                "The same executor evidence has already been inspected.",
            ));
        }
        let hypothesis = excerpt(hypothesis, 512);
        let mut note = format!(
            "Solver question\n{hypothesis}\nRecorded executor events for attempt {attempt}\n{}",
            events.join("\n")
        );
        if page.more {
            note.push_str("\nFurther events are available in the job log.");
        }
        let command = Command::new(
            format!("incident/{}/inspect", incident.id),
            self.ticket.id,
            &proof,
        )?;
        *incident = scope
            .update_incident_at(incident.id, &command, self.ticket.revision, |current| {
                let now = Utc::now();
                if current.revision != incident.revision
                    || !pending(&current.actions).is_some_and(|request| {
                        request.request_id == Some(self.ticket.id)
                            && now < request.created_at + DEADLINE
                    })
                {
                    return Err(Error::Conflict(
                        "Inspection request is no longer current.".into(),
                    ));
                }
                let entry =
                    decision::append(current, "AirStrike", IncidentCommand::Note, &note, now);
                entry.request_id = Some(self.ticket.id);
                entry.target_revision = self.ticket.revision;
                entry.digest = proof;
                Ok(())
            })
            .await?;
        self.prompt["inspection"] = json!({
            "attempt":attempt, "solver_hypothesis":hypothesis, "executor_events":events, "truncated":page.more
        });
        Ok(Inspection::Collected)
    }
}
