//! Provider work runs outside the command transaction. Recheck the role and
//! Target controls throughout the turn and await cancellation before settling.

use super::{
    advice::{self, Advice},
    consultation::{DEADLINE, pending},
    context::Context,
    inspection::Inspection,
    resources::{Resources, affected},
};
use crate::agents::Agents;
use airstrike_model::{Access, Agent, AgentRole, Incident};
use airstrike_storage::{Command, Error, Result, Scope};
use chrono::Utc;
use tokio::time::{Duration, sleep};
use tokio_util::sync::CancellationToken;

impl Context {
    pub async fn complete(
        mut self,
        scope: Scope,
        mut incident: Incident,
        agents: Agents,
        resources: Resources,
        cancel: CancellationToken,
    ) -> Result<()> {
        let (actor, mut advice) = match self
            .assess(&scope, &mut incident, &agents, &resources, cancel)
            .await
        {
            Ok(result) => result,
            Err(_) => (
                "AirStrike".into(),
                Advice::note(
                    "The assessment stopped. Check access and the current Target revision.",
                ),
            ),
        };
        if self.ticket.role == AgentRole::Solver {
            advice.note = format!("{}\n{}", self.summary, advice.note);
        }
        let ticket = self.ticket;
        let command = Command::new(
            format!("incident/{}/receipt", incident.id),
            ticket.id,
            &ticket.evidence,
        )?;
        let stored = scope
            .update_incident_at(incident.id, &command, ticket.revision, |current| {
                ticket.finish(current, incident.revision, &actor, &advice, Utc::now())
            })
            .await;
        match stored {
            Ok(_) => Ok(()),
            Err(Error::Conflict(_)) => {
                // A changed Target voids the consultation. Preserve only the
                // fact that it ended, never the outdated recommendation.
                scope
                    .update_incident(incident.id, &command, |current| {
                        ticket.finish(current, 0, "AirStrike", &advice, Utc::now())
                    })
                    .await?;
                Ok(())
            }
            Err(error) => Err(error),
        }
    }

    async fn assess(
        &mut self,
        scope: &Scope,
        incident: &mut Incident,
        agents: &Agents,
        resources: &Resources,
        cancel: CancellationToken,
    ) -> Result<(String, Advice)> {
        let detail = scope.detail().await?;
        if !self.current(scope, incident).await || cancel.is_cancelled() {
            return Err(Error::Forbidden);
        }
        if self.ticket.role == AgentRole::Solver {
            let run = scope.run(incident.run_id).await?;
            if let Some(job) = affected(incident, &run)? {
                let facts = match resources.inspect(scope, &run, job).await {
                    Ok(text) => text,
                    Err(Error::Conflict(text)) => text,
                    Err(_) => "Host verification unavailable. Keep any quarantine in place.".into(),
                };
                self.summary.push(' ');
                self.summary.push_str(&facts);
                self.prompt["host_check"] = facts.into();
            }
        }
        let agent = match advice::select(&detail.definition, self.ticket.role) {
            Ok(agent) => agent,
            Err(note) => return Ok(("AirStrike".into(), Advice::note(&note))),
        };
        if !self.current(scope, incident).await || cancel.is_cancelled() {
            return Err(Error::Forbidden);
        }
        let actor = format!(
            "{} · {} / {} {}",
            agent.key, agent.provider, agent.model, agent.effort
        );
        let mut answer = self
            .consult(scope, incident, agents, agent, cancel.clone())
            .await;
        if let Some(attempt) = answer.inspect_attempt.take() {
            if cancel.is_cancelled() || !self.current(scope, incident).await {
                return Err(Error::Forbidden);
            }
            match self.inspect(scope, incident, attempt, &answer.note).await? {
                Inspection::Stop(reason) => {
                    answer.note.push('\n');
                    answer.note.push_str(reason);
                }
                Inspection::Collected => {
                    if cancel.is_cancelled() || !self.current(scope, incident).await {
                        return Err(Error::Forbidden);
                    }
                    answer = self.consult(scope, incident, agents, agent, cancel).await;
                    if answer.inspect_attempt.take().is_some() {
                        answer.note.push_str(
                            "\nInspection complete. Ask the owner if further evidence is needed.",
                        );
                    }
                }
            }
        }
        Ok((actor.trim_end().into(), answer))
    }

    async fn current(&self, scope: &Scope, incident: &Incident) -> bool {
        scope
            .authorize(Access::Operator)
            .await
            .is_ok_and(|t| !t.archived && t.revision == self.ticket.revision)
            && scope
                .incident(incident.id)
                .await
                .is_ok_and(|i| i.revision == incident.revision)
    }

    async fn consult(
        &self,
        scope: &Scope,
        incident: &Incident,
        agents: &Agents,
        agent: &Agent,
        cancel: CancellationToken,
    ) -> Advice {
        let payload = self.prompt.to_string();
        let turn = agents.consult(
            scope.target_id(),
            agent,
            advice::instructions(agent.role),
            &payload,
            cancel.clone(),
        );
        let remaining = pending(&incident.actions)
            .filter(|request| request.request_id == Some(self.ticket.id))
            .and_then(|request| (request.created_at + DEADLINE - Utc::now()).to_std().ok());
        let Some(remaining) = remaining else {
            return Advice::note("The consultation exceeded its deadline.");
        };
        let deadline = sleep(remaining);
        tokio::pin!(turn, deadline);
        let reason = loop {
            tokio::select! {
                biased;
                _ = cancel.cancelled() => break "The service stopped this consultation.",
                _ = &mut deadline => break "The consultation exceeded its deadline.",
                result = &mut turn => return match result {
                    Ok(reply) => Advice::from_reply(agent.role, &reply),
                    Err(reason) => Advice::note(&format!("No model assessment was recorded. {reason}")),
                },
                _ = sleep(Duration::from_secs(2)) => {
                    if !self.current(scope, incident).await {
                        break "The incident, Target or access changed.";
                    }
                }
            }
        };
        cancel.cancel();
        let _ = turn.await;
        Advice::note(reason)
    }
}
