//! Check the entire request, including any future launch, before saving
//! changes. Storage rechecks membership and revision under its write lock.

use airstrike_model::{AgentRole, Message, Run, SaveDefinition, TargetDetail};
use airstrike_storage::{Error, Result};

use super::{Pending, outcome::Completion};
use crate::{
    agents::{Agents, Mode},
    prepare_run, validate_edit,
};

pub(super) struct Staged {
    reply: Message,
    save: Option<SaveDefinition>,
    run: Option<Run>,
}

impl Pending {
    pub(super) fn stage(&self, service: &Agents, completion: Completion) -> Result<Staged> {
        let Completion {
            reply,
            changes,
            launch,
        } = completion;
        let mut candidate = self.detail.clone();
        let save = if let Some(definition) = changes {
            validate_edit(candidate.target.access, &candidate.definition, &definition)?;
            let revision = candidate.target.revision;
            candidate.target.revision = revision
                .checked_add(1)
                .ok_or_else(|| Error::Conflict("Target revision exhausted.".into()))?;
            candidate.definition = definition.clone();
            let reason = if reply.model.is_empty() {
                format!("User endorsement in message {}", self.message.id)
            } else {
                format!(
                    "Agent {} responding to message {}",
                    self.agent.key, self.message.id
                )
            };
            Some(SaveDefinition {
                revision,
                definition,
                reason,
            })
        } else {
            None
        };
        let run = if let Some(selection) = launch {
            if self.mode != Mode::Run || self.agent.role != AgentRole::Coordinator {
                return Err(Error::Forbidden);
            }
            Some(self.plan(service, &candidate, &selection)?)
        } else {
            None
        };
        Ok(Staged { reply, save, run })
    }

    fn plan(
        &self,
        service: &Agents,
        detail: &TargetDetail,
        selection: &airstrike_model::LaunchScope,
    ) -> Result<Run> {
        service.capabilities(detail).map_err(Error::Conflict)?;
        let actor = format!("{} for {}", self.agent.key, self.message.actor);
        prepare_run(detail, selection, None, &actor)
    }
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeMap, sync::Arc};

    use super::*;
    use airstrike_model::{Access, Binding, LaunchScope, SendMessage};
    use uuid::Uuid;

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
            },
        )
        .unwrap();
        let request = |campaign: &str| {
            let mut revision = pending.detail.definition.clone();
            revision.behaviors[0].description = "New working revision".into();
            Completion {
                reply: Message {
                    model: "model".into(),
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
        let save = staged.save.unwrap();
        let plan = staged.run.unwrap().plan;
        assert_eq!(save.revision, 3);
        assert_eq!(plan.revision, 4);
        assert_eq!(plan.definition, save.definition);
        assert_eq!(plan.scope.campaign, "viewer");
    }
}
