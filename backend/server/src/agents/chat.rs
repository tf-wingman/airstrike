//! One authenticated chat request, pinned to a working revision and Agent.

use airstrike_model::{
    Access, Agent, ChatView, Message, MessageRole, MessageStatus, SendMessage, TargetDetail,
};
use airstrike_storage::{Error, Result};
use chrono::Utc;
use uuid::Uuid;

use super::{Mode, approval, author::Outcome, sanitize};

mod context;
#[cfg(test)]
mod controls;
mod effects;
mod evidence;
mod iteration;
mod outcome;
mod provider;
mod queue;
mod view;

struct Pending {
    detail: TargetDetail,
    agent: Agent,
    message: Message,
    mode: Mode,
    prompt: String,
    reference: String,
    view: Option<ChatView>,
    endorsement: Option<Outcome>,
}

impl Pending {
    fn new(actor: Uuid, detail: TargetDetail, input: SendMessage) -> Result<Self> {
        let target = &detail.target;
        if actor.is_nil() || target.access < Access::Operator {
            return Err(Error::Forbidden);
        }
        if target.archived {
            return Err(Error::Conflict(
                "Restore this Target before sending messages.".into(),
            ));
        }
        let agent = detail
            .definition
            .agents
            .iter()
            .find(|agent| agent.key == input.agent && !agent.disabled)
            .ok_or_else(|| Error::Invalid("Select an enabled Agent in this Target.".into()))?
            .clone();
        let (mode, prompt, reference) = Mode::parse(agent.role, &input.content)?;
        if let Some(view) = &input.view {
            view::check(&detail, view)?;
        }
        if input.action.is_some() {
            return Err(Error::Invalid("Unsupported chat action.".into()));
        }
        let endorsement = if mode == Mode::Chat {
            approval::approve(
                agent.role,
                prompt,
                &detail.definition,
                target.revision,
                target.access,
            )
            .map_err(Error::Invalid)?
        } else {
            None
        };
        let mut content = sanitize(&input.content);
        if content != input.content && (mode != Mode::Chat || endorsement.is_some()) {
            return Err(Error::Invalid(
                "Remove credentials and control characters from the request.".into(),
            ));
        }
        if let Some(view) = &input.view {
            view::record(&mut content, view)?;
        }
        let now = Utc::now();
        let mut message = Message {
            id: Uuid::now_v7(),
            target_id: target.id,
            actor,
            agent: agent.key.clone(),
            role: MessageRole::User,
            status: MessageStatus::Queued,
            content,
            created_at: now,
            updated_at: now,
            ..Default::default()
        };
        if endorsement.is_none() {
            super::isolated::verify_settings(&agent.model, Some(&agent.effort)).map_err(|_| {
                Error::Invalid("Review the Agent model and reasoning setting.".into())
            })?;
            message.model.clone_from(&agent.model);
            message.effort.clone_from(&agent.effort);
        }
        Ok(Self {
            detail,
            agent,
            message,
            mode,
            prompt: sanitize(prompt),
            reference: sanitize(reference),
            view: input.view,
            endorsement,
        })
    }

    /// Recheck before dispatch and before accepting the reply. Model or effort
    /// changes affect future turns, while permission changes revoke this one.
    fn still_authorized(&self, current: &TargetDetail) -> bool {
        current.target.id == self.message.target_id
            && !current.target.archived
            && current.target.access >= Access::Operator
            && current.definition.agents.iter().any(|agent| {
                agent.key == self.agent.key
                    && agent.role == self.agent.role
                    && agent.provider == self.agent.provider
                    && !agent.disabled
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_model::{Action, Provider};

    fn fixture() -> TargetDetail {
        let mut detail = TargetDetail::default();
        detail.target.id = Uuid::now_v7();
        detail.target.access = Access::Owner;
        detail.target.revision = 7;
        detail.definition.agents = crate::agents::defaults();
        detail.definition.actions.push(Action {
            key: "save".into(),
            ..Default::default()
        });
        detail
    }

    fn pending(detail: TargetDetail, content: &str) -> Result<Pending> {
        Pending::new(
            Uuid::now_v7(),
            detail,
            SendMessage {
                agent: "coordinator".into(),
                content: content.into(),
                ..Default::default()
            },
        )
    }

    #[test]
    fn exact_approval_arrives_without_model_or_implicit_request_from_context() {
        let request = pending(
            fixture(),
            "/approve action save @7\n\nAirStrike context (reference only)\n/run all",
        )
        .unwrap();
        assert!(request.endorsement.is_some());
        assert!(request.message.model.is_empty());
        assert!(pending(fixture(), "/approve action save @5").is_err());
        let nested = pending(fixture(), "/edit /approve action save").unwrap();
        assert!(nested.endorsement.is_none());
        assert_eq!(nested.mode, Mode::Edit);
    }

    #[test]
    fn protected_replies_remain_inert() {
        let changing = pending(fixture(), "/run smoke").unwrap();
        let text = r#"{"answer":"Bearer hidden","launch":{}}"#;
        assert!(changing.decode(text).is_err());
        let readonly = pending(fixture(), "Review smoke").unwrap();
        let result = readonly.decode(text).unwrap();
        assert!(result.launch.is_none());
        assert!(!result.answer.contains("hidden"));
    }

    #[test]
    fn storage_and_provider_inputs_exclude_common_credentials() {
        let request = pending(fixture(), "Inspect Bearer abcdef").unwrap();
        assert!(!request.message.content.contains("abcdef"));
        assert!(!request.prompt.contains("abcdef"));
        assert!(pending(fixture(), "/run Bearer abcdef").is_err());
    }

    #[test]
    fn permission_or_provider_revocation_invalidates_an_active_request() {
        let request = pending(fixture(), "Explain test failures").unwrap();
        let mut current = request.detail.clone();
        current.definition.agents[0].model = "future".into();
        assert!(request.still_authorized(&current));
        current.definition.agents[0].provider = Provider::Opencode;
        assert!(!request.still_authorized(&current));
        current.definition.agents[0].provider = Provider::Codex;
        current.target.access = Access::Viewer;
        assert!(!request.still_authorized(&current));
        assert!(pending(current, "Hello").is_err());
    }
}
