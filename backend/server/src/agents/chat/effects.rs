//! Check the entire request, including any future launch, before saving
//! changes. Storage rechecks membership and revision under its write lock.

use airstrike_core::planner;
use airstrike_model::{
    Access, AgentRole, Definition, Message, Plan, Run, SaveDefinition, TargetDetail, Task,
};
use airstrike_storage::{Command, Error, Result, Scope};
use tokio_util::sync::CancellationToken;

use super::{Pending, outcome::Completion, provider::Failure};
use crate::{
    agents::{Agents, Mode},
    dispatcher::Dispatcher,
    prepare_run_with_bindings, validate_edit,
};

pub(super) struct Staged {
    reply: Message,
    save: Option<(SaveDefinition, Access)>,
    pub(super) run: Option<Run>,
    grants: Option<String>,
}

/// Authoring appends additions and preserves every untouched row in place.
/// Operators may add planning records and extensions. Only an owner can
/// revise, endorse or remove existing ones through the Coordinator.
fn minimum_access(current: &Definition, next: &Definition) -> Access {
    if current.hosts != next.hosts
        || current.resources != next.resources
        || !next.dimensions.starts_with(&current.dimensions)
        || !next.matrices.starts_with(&current.matrices)
        || (current.matrices.is_empty() && !next.matrices.is_empty() && !current.actions.is_empty())
        || !next.campaigns.starts_with(&current.campaigns)
        || !next.programs.starts_with(&current.programs)
    {
        Access::Owner
    } else {
        Access::Operator
    }
}

impl Pending {
    pub(super) fn stage(&self, service: &Agents, completion: Completion) -> Result<Staged> {
        let Completion {
            reply,
            changes,
            launch,
        } = completion;
        let mut candidate = std::borrow::Cow::Borrowed(&self.detail);
        let save = if let Some(definition) = changes {
            let candidate = candidate.to_mut();
            let minimum = minimum_access(&candidate.definition, &definition);
            let inventory_changed = candidate.definition.hosts != definition.hosts;
            if candidate.target.access < minimum {
                return Err(Error::Forbidden);
            }
            validate_edit(candidate.target.access, &candidate.definition, &definition)?;
            let revision = candidate.target.revision;
            candidate.target.revision = revision
                .checked_add(1)
                .ok_or_else(|| Error::Conflict("Target revision exhausted.".into()))?;
            candidate.definition = definition.clone();
            if inventory_changed {
                // A newly enabled Host must still have its operator grant.
                // Storage rechecks its identity and dedication on save.
                service.capabilities(candidate).map_err(Error::Invalid)?;
            }
            let attribution = if reply.model.is_empty() {
                let operation = if self.prompt.starts_with("/approve") {
                    "endorsement"
                } else {
                    "control change"
                };
                format!("User {operation} in message {}", self.message.id)
            } else {
                format!(
                    "Agent {} responding to message {}",
                    self.agent.key, self.message.id
                )
            };
            // The full explanation stays with the linked chat reply. The
            // revision list needs a readable reason even when chat is closed.
            let explanation = reply.content.lines().next().unwrap_or_default();
            let end = explanation.floor_char_boundary(512);
            let suffix = if explanation.len() > end { "…" } else { "" };
            Some((
                SaveDefinition {
                    revision,
                    definition,
                    reason: format!("{attribution}. {}{suffix}", &explanation[..end]),
                },
                minimum,
            ))
        } else {
            None
        };
        let run = if let Some(selection) = launch {
            if !self.mode.launches() || self.agent.role != AgentRole::Coordinator {
                return Err(Error::Forbidden);
            }
            Some(self.plan(service, &candidate, &selection)?)
        } else {
            None
        };
        let grants = (self.mode == Mode::Iterate && run.is_some())
            .then(|| self.iteration_grants(service))
            .transpose()?;
        Ok(Staged {
            reply,
            save,
            run,
            grants,
        })
    }

    fn plan(
        &self,
        service: &Agents,
        detail: &TargetDetail,
        selection: &airstrike_model::LaunchScope,
    ) -> Result<Run> {
        let bindings: Vec<_> = service
            .capabilities(detail)
            .map_err(Error::Conflict)?
            .into_values()
            .cloned()
            .collect();
        let actor = format!("{} for {}", self.agent.key, self.message.actor);
        let run = prepare_run_with_bindings(detail, selection, None, &actor, &bindings)?;
        if self.mode == Mode::Iterate && exercises_fixture(&run.plan) {
            return Err(Error::Invalid(
                "Choose a product workflow for iteration. Use /run to exercise an Echo fixture."
                    .into(),
            ));
        }
        Ok(run)
    }
}

/// An existing demo may be selected directly or pulled in by a dependency.
/// Dormant fixtures elsewhere in the Target do not constrain the selection.
fn exercises_fixture(plan: &Plan) -> bool {
    let cases: std::collections::BTreeMap<_, _> = plan
        .definition
        .cases
        .iter()
        .map(|case| (&case.key, case))
        .collect();
    plan.assignments.iter().any(|assignment| {
        let case = cases[&assignment.case];
        planner::active_steps(assignment, case)
            .into_iter()
            .any(|index| matches!(case.steps[index].task, Task::Echo { .. }))
    })
}

impl Staged {
    /// Bind both effects to the originating user message. A launch is a
    /// separate commit so the saved revision remains useful on contention.
    pub(super) async fn apply(
        mut self,
        request: &Pending,
        scope: &Scope,
        dispatcher: &Dispatcher,
        cancel: &CancellationToken,
    ) -> std::result::Result<Message, Failure> {
        request.authorized(scope).await?;
        check_stop(cancel)?;
        let id = request.message.id;
        let followup = self
            .run
            .as_ref()
            .is_some_and(|run| run.parent_run_id.is_some());
        let mut saved = None;
        if let Some((change, minimum)) = self.save {
            // A later scan can reproduce old findings, even when the model
            // has never seen the human's removal in its conversation.
            scope.prevent_reintroduction(&change.definition).await?;
            check_stop(cancel)?;
            let operation = if followup {
                "chat.refine"
            } else {
                "chat.definition"
            };
            let command = Command::new(operation, id, &change)?;
            let accepted = scope
                .save_definition_as(&command, &change, minimum)
                .await
                .map_err(settle)?;
            let revision = accepted.target.revision;
            saved = Some(revision);
            self.reply
                .content
                .push_str(&format!("\n\nSaved Target revision {revision}."));
        }
        if let Some(run) = self.run {
            let launch = async {
                scope.check_bindings(&run.plan.definition).await?;
                check_stop(cancel)?;
                let operation = if followup {
                    "chat.repeat"
                } else {
                    "chat.launch"
                };
                let command = Command::new(operation, id, &run.plan.digest)?;
                let accepted = match self.grants {
                    Some(grants) => {
                        scope
                            .create_iteration_run(&command, run.plan.revision, &run, id, &grants)
                            .await
                    }
                    None => scope.create_run(&command, run.plan.revision, &run).await,
                }
                .map_err(settle)?;
                dispatcher.spawn(scope.clone());
                Ok::<_, Failure>(accepted.id)
            }
            .await;
            match launch {
                Ok(run_id) => self
                    .reply
                    .content
                    .push_str(&format!("\n\nStarted run {run_id}.")),
                Err(mut error) => {
                    if let Some(revision) = saved {
                        error.1 = format!("Saved Target revision {revision}. {}", error.1);
                    }
                    return Err(error);
                }
            }
        }
        Ok(self.reply)
    }
}

pub(super) fn check_stop(cancel: &CancellationToken) -> std::result::Result<(), Failure> {
    if cancel.is_cancelled() {
        Err(airstrike_providers::Error::Interrupted.into())
    } else {
        Ok(())
    }
}

fn settle(error: Error) -> Failure {
    if matches!(error, Error::Internal(_)) {
        Failure(
            airstrike_model::MessageStatus::Uncertain,
            "Could not confirm the request. Check Target history before retrying.".into(),
        )
    } else {
        error.into()
    }
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeMap, sync::Arc};

    use super::*;
    use airstrike_model::{Binding, LaunchScope, SendMessage};
    use uuid::Uuid;

    #[test]
    fn corrections_require_owner_access_before_the_write_and_under_the_lock() {
        let mut current = Definition::default();
        current.dimensions.push(Default::default());
        current.matrices.push(Default::default());
        current.campaigns.push(Default::default());
        current.programs.push(Default::default());
        let mut next = current.clone();
        next.dimensions.push(Default::default());
        next.matrices.push(Default::default());
        next.campaigns.push(Default::default());
        next.programs.push(Default::default());
        assert_eq!(minimum_access(&current, &next), Access::Operator);
        for change in [
            |next: &mut Definition| next.dimensions.clear(),
            |next: &mut Definition| next.matrices[0].name = "Edited matrix".into(),
            |next: &mut Definition| next.campaigns[0].name = "Revised".into(),
            |next: &mut Definition| next.programs[0].content = "Revised".into(),
            |next: &mut Definition| next.hosts.push(Default::default()),
            |next: &mut Definition| next.resources.push(Default::default()),
        ] {
            let mut next = current.clone();
            change(&mut next);
            assert_eq!(minimum_access(&current, &next), Access::Owner);
        }
    }

    #[test]
    fn adopting_named_coverage_for_existing_actions_requires_the_owner() {
        let mut current = Definition::default();
        current.actions.push(Default::default());
        let mut next = current.clone();
        next.matrices.push(Default::default());
        assert_eq!(minimum_access(&current, &next), Access::Owner);
        assert_eq!(
            minimum_access(&Definition::default(), &next),
            Access::Operator
        );
    }

    #[test]
    fn coordinator_cell_edits_change_only_the_next_preview_for_an_owner() {
        let mut detail = TargetDetail::default();
        detail.target.id = Uuid::now_v7();
        detail.target.revision = 5;
        detail.definition =
            serde_json::from_str(include_str!("../../../../../examples/document-checks.json"))
                .unwrap();
        detail.definition.agents = crate::agents::defaults();
        detail.definition.matrices = serde_json::from_value(serde_json::json!([{
            "key":"editing","dimensions":["role"],"columns":["action:save"],"origin":"manual",
            "variants":[
                {"config":{"role":"editor"},"cells":{"action:save":"required"}},
                {"config":{"role":"viewer"},"cells":{"action:save":"required"}}
            ]
        }]))
        .unwrap();
        let service = Agents::new(Default::default(), Default::default());
        let stage = |access| {
            let mut current = detail.clone();
            current.target.access = access;
            let turn = Pending::new(
                Uuid::now_v7(),
                current,
                SendMessage {
                    agent: "coordinator".into(),
                    content: "/edit In Editing, untick Save for viewers.".into(),
                    ..Default::default()
                },
            )
            .unwrap();
            let reply = r#"{"answer":"Remove one requirement.","cell_edits":[{
                "matrix":"editing","column":"action:save","config":{"role":"viewer"},
                "from":"required","intent":"off"
            }]}"#;
            let proposal = turn.decode(reply).unwrap();
            turn.stage(
                &service,
                Completion {
                    reply: turn.reply(proposal.answer, "model".into(), "high".into()),
                    changes: proposal.changes,
                    launch: proposal.launch,
                },
            )
        };
        assert!(matches!(stage(Access::Operator), Err(Error::Forbidden)));
        let staged = stage(Access::Owner).unwrap();
        assert!(staged.run.is_none());
        let (change, minimum) = staged.save.unwrap();
        assert_eq!(minimum, Access::Owner);
        assert_eq!(change.revision, detail.target.revision);
        let scope = LaunchScope::default();
        let old = planner::compile(&detail, &scope).unwrap();
        assert_eq!(old.assignments.len(), 2);
        detail.definition = change.definition;
        detail.target.revision += 1;
        let next = planner::compile(&detail, &scope).unwrap();
        assert_eq!(next.assignments.len(), 1);
        assert_eq!(next.assignments[0].case, "editor-save");
        assert_eq!(old.definition.cases, next.definition.cases);
    }

    #[test]
    fn a_lost_database_reply_cannot_be_reported_as_a_safe_retry() {
        use airstrike_model::MessageStatus;
        let failure = settle(Error::Internal(anyhow::anyhow!("private error")));
        assert_eq!(failure.0, MessageStatus::Uncertain);
        assert!(!failure.1.contains("private error"));
        let token = CancellationToken::new();
        token.cancel();
        assert_eq!(
            check_stop(&token).unwrap_err().0,
            MessageStatus::Interrupted
        );
    }

    #[test]
    fn unattended_iteration_skips_demo_tasks_outside_the_selected_scope() {
        let mut detail = TargetDetail::default();
        detail.target.id = Uuid::now_v7();
        detail.target.access = Access::Owner;
        detail.target.revision = 1;
        detail.definition =
            serde_json::from_str(include_str!("../../../../../examples/document-checks.json"))
                .unwrap();
        detail.definition.agents = crate::agents::defaults();
        let pending = Pending::new(
            Uuid::now_v7(),
            detail.clone(),
            SendMessage {
                agent: "coordinator".into(),
                content: "/iterate".into(),
                ..Default::default()
            },
        )
        .unwrap();
        let binding = Binding {
            key: "local".into(),
            enabled: true,
            commands: vec!["check".into()],
            ..Default::default()
        };
        let service = Agents::new(Default::default(), Default::default()).with_bindings(
            Arc::new(BTreeMap::from([(binding.key.clone(), binding)])),
            Arc::default(),
        );
        let selection = LaunchScope {
            campaign: "viewer".into(),
            ..Default::default()
        };
        assert!(
            pending
                .plan(&service, &detail, &selection)
                .unwrap_err()
                .to_string()
                .contains("Echo")
        );
        for step in &mut detail.definition.cases[1].steps {
            step.task = Task::Command {
                command: "check".into(),
            };
        }
        assert!(pending.plan(&service, &detail, &selection).is_ok());
    }

    #[test]
    fn coordinator_routes_one_authored_step_under_the_current_host_grants() {
        let mut detail = TargetDetail::default();
        detail.target.id = Uuid::now_v7();
        detail.target.access = Access::Owner;
        detail.target.revision = 1;
        detail.definition =
            serde_json::from_str(include_str!("../../../../../examples/document-checks.json"))
                .unwrap();
        detail.definition.agents = crate::agents::defaults();
        detail.definition.cases.clear();
        let pending = Pending::new(
            Uuid::now_v7(),
            detail,
            SendMessage {
                agent: "coordinator".into(),
                content: "/run Check Save for each role.".into(),
                ..Default::default()
            },
        )
        .unwrap();
        let proposal = r#"{
            "answer":"Check the save decision.",
            "changes":{"cases":[{"key":"save","source":"User request","steps":[{
                "key":"attempt","action":"save","behaviors":["accepted","refused"],
                "task":{"kind":"command_map","routes":[
                    {"when":{"role":["editor"]},"command":"write"},
                    {"when":{"role":["viewer"]},"command":"check-refusal"}
                ]}
            }]}]},
            "launch":{"cases":["save"]}
        }"#;
        let reply = pending.decode(proposal).unwrap();
        let completion = Completion {
            reply: pending.reply(reply.answer, "model".into(), "high".into()),
            changes: reply.changes,
            launch: reply.launch,
        };
        let binding = Binding {
            key: "local".into(),
            enabled: true,
            commands: vec!["check-refusal".into()],
            ..Default::default()
        };
        let service = Agents::new(Default::default(), Default::default()).with_bindings(
            Arc::new(BTreeMap::from([(binding.key.clone(), binding)])),
            Arc::default(),
        );
        let staged = pending.stage(&service, completion).unwrap();
        let plan = staged.run.unwrap().plan;
        assert_eq!(plan.definition, staged.save.unwrap().0.definition);
        assert_eq!(plan.assignments.len(), 2);
        let assignments: BTreeMap<_, _> = plan
            .assignments
            .iter()
            .map(|job| (job.config["role"].as_str(), job))
            .collect();
        assert_eq!(assignments["viewer"].hosts, ["local"]);
        assert!(assignments["editor"].hosts.is_empty());
        assert!(assignments["editor"].blocked.contains("write"));
    }

    #[test]
    fn launch_is_compiled_against_the_proposed_revision_and_current_grants() {
        let mut detail = TargetDetail::default();
        detail.target.id = Uuid::now_v7();
        detail.target.access = Access::Owner;
        detail.target.revision = 3;
        detail.definition =
            serde_json::from_str(include_str!("../../../../../examples/document-checks.json"))
                .unwrap();
        detail.definition.agents = crate::agents::defaults();
        let pending = Pending::new(
            Uuid::now_v7(),
            detail,
            SendMessage {
                agent: "coordinator".into(),
                content: "/run viewer".into(),
                ..Default::default()
            },
        )
        .unwrap();
        let request = |campaign: &str| {
            let mut revision = pending.detail.definition.clone();
            revision.behaviors[0].description = "New working revision".into();
            Completion {
                reply: Message {
                    model: "model".into(),
                    content: format!(
                        "Record the new behavior. {}\nPrivate details",
                        "ế".repeat(300)
                    ),
                    ..Default::default()
                },
                changes: Some(revision),
                launch: Some(LaunchScope {
                    campaign: campaign.into(),
                    ..Default::default()
                }),
            }
        };
        let service = Agents::new(Default::default(), Default::default());
        assert!(pending.stage(&service, request("viewer")).is_err());
        let binding = Binding {
            key: "local".into(),
            enabled: true,
            ..Default::default()
        };
        let service = service.with_bindings(
            Arc::new(BTreeMap::from([(binding.key.clone(), binding)])),
            Arc::default(),
        );
        assert!(pending.stage(&service, request("unknown")).is_err());
        let staged = pending.stage(&service, request("viewer")).unwrap();
        let (save, minimum) = staged.save.unwrap();
        assert_eq!(minimum, Access::Operator);
        let plan = staged.run.unwrap().plan;
        assert_eq!(save.revision, 3);
        assert!(save.reason.contains(&pending.message.id.to_string()));
        assert!(save.reason.contains("Record the new behavior."));
        assert!(save.reason.ends_with('…'));
        assert!(!save.reason.contains("Private details"));
        assert_eq!(plan.revision, 4);
        assert_eq!(plan.definition, save.definition);
        assert_eq!(plan.scope.campaign, "viewer");
        let mut unsupported = request("viewer");
        for case in &mut unsupported.changes.as_mut().unwrap().cases {
            for step in &mut case.steps {
                step.task = airstrike_model::Task::Command {
                    command: "unavailable".into(),
                };
            }
        }
        let blocked = pending.stage(&service, unsupported).unwrap().run.unwrap();
        assert!(
            blocked
                .plan
                .assignments
                .iter()
                .all(|a| !a.blocked.is_empty())
        );
    }
}
