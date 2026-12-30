//! One authenticated chat request, pinned to a working revision and Agent.

use airstrike_model::{
    Access, Agent, AgentRole, ChatAction, ChatView, Message, MessageRole, MessageStatus,
    SendMessage, TargetDetail,
};
use airstrike_storage::{Error, Result};
use chrono::Utc;
use uuid::Uuid;

use super::{Mode, approval, author::Outcome, sanitize};

mod changes;
mod context;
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
    matrix_window: Option<changes::Window>,
    reference: String,
    view: Option<ChatView>,
    saved_row: Option<usize>,
    direct: Option<Outcome>,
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
        let (matrix_window, prompt) =
            changes::request(agent.role, mode, target.revision, prompt).map_err(Error::Invalid)?;
        if let Some(view) = &input.view {
            view::check(&detail, view)?;
        }
        // Direct controls require an explicit flag AND the entire human
        // request must agree with the selected object and requested change.
        // Provider output, attachments and old conversation text never enter
        // this branch. Ordinary messages remain read-only.
        let direct = if let Some(action) = input.action {
            let view = input.view.as_ref().ok_or_else(|| {
                Error::Invalid("Select a control in the current view first.".into())
            })?;
            if agent.role != AgentRole::Coordinator
                || !matches!(mode, Mode::Chat | Mode::Edit)
                || ChatAction::for_view(&input.content, &view.kind) != Some(action)
            {
                return Err(Error::Invalid(
                    "Send a single on or off request for the selected control to the Coordinator."
                        .into(),
                ));
            }
            Some(controls::change(&detail, view, action)?)
        } else if mode == Mode::Chat {
            approval::approve(
                agent.role,
                prompt,
                &detail.definition,
                target.revision,
                target.access,
            )
            .map_err(Error::Invalid)?
        } else {
            if mode == Mode::Edit && ChatAction::from_request(prompt).is_some() {
                return Err(Error::Invalid(
                    "Select the control and confirm the exact change with the Coordinator.".into(),
                ));
            }
            None
        };
        // An endorsement is a deterministic change even though its mode is
        // Chat. Only a validated control action can write from a selected tick.
        let writes = direct.is_some() || !matches!(mode, Mode::Chat | Mode::Review);
        if writes
            && input.action.is_none()
            && let Some(view) = &input.view
            && (view.dirty
                || view.run_id.is_some()
                || matches!(view.kind.as_str(), "revision" | "cell" | "row"))
        {
            return Err(Error::Invalid(
                "Use a saved working view without a row or cell selection for a Target-wide command.".into(),
            ));
        }
        let mut content = sanitize(&input.content);
        if content != input.content && (mode != Mode::Chat || direct.is_some()) {
            return Err(Error::Invalid(
                "Remove credentials and control characters from the request.".into(),
            ));
        }
        let saved_row = if let Some(view) = &input.view {
            let row = view::saved_row(&detail, view);
            view::record(&mut content, view, row)?;
            row
        } else {
            None
        };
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
        if direct.is_none() {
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
            matrix_window,
            reference: sanitize(reference),
            view: input.view,
            saved_row,
            direct,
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
        assert!(request.direct.is_some());
        assert!(request.message.model.is_empty());
        assert!(pending(fixture(), "/approve action save @5").is_err());
        let nested = pending(fixture(), "/edit /approve action save").unwrap();
        assert!(nested.direct.is_none());
        assert_eq!(nested.mode, Mode::Edit);
    }

    #[test]
    fn explicit_control_request_needs_no_provider_and_cannot_be_broadened() {
        use airstrike_model::{CellIntent, ChatAction};
        let mut detail = fixture();
        detail.definition.matrices.push(
            serde_json::from_value(serde_json::json!({
                "key":"lifecycle", "dimensions":["credential"], "columns":["action:save"],
                "variants":[{"config":{"credential":"Keyfile"}, "cells":{"action:save":"off"}}]
            }))
            .unwrap(),
        );
        let view = ChatView {
            target_id: detail.target.id,
            revision: 7,
            page: "matrix".into(),
            kind: "cell".into(),
            key: "lifecycle".into(),
            column: "action:save".into(),
            config: [("credential".into(), "Keyfile".into())].into(),
            from: Some(CellIntent::Off),
            ..Default::default()
        };
        let body = SendMessage {
            agent: "coordinator".into(),
            content: "Turn on this button in this matrix".into(),
            view: Some(view.clone()),
            action: Some(ChatAction::Enable),
        };
        let submit = |input| Pending::new(Uuid::now_v7(), detail.clone(), input);
        let request = submit(body.clone()).unwrap();
        assert_eq!(request.saved_row, Some(1));
        assert!(request.message.content.contains("saved row 1"));
        assert!(!request.message.content.contains("Keyfile"));
        assert!(request.message.model.is_empty());
        let outcome = request.direct.unwrap();
        assert!(outcome.launch.is_none());
        assert_eq!(
            outcome.changes.unwrap().matrices[0].variants[0].cells["action:save"],
            CellIntent::Required
        );
        let plain = submit(SendMessage {
            action: None,
            ..body.clone()
        })
        .unwrap();
        assert!(plain.direct.is_none());
        assert_eq!(plain.mode, Mode::Chat);
        for invalid in [
            SendMessage {
                content: "/edit Turn on this button in this matrix".into(),
                action: None,
                ..body.clone()
            },
            SendMessage {
                view: None,
                ..body.clone()
            },
            SendMessage {
                agent: "analyst".into(),
                ..body.clone()
            },
            SendMessage {
                action: Some(ChatAction::Disable),
                ..body.clone()
            },
            SendMessage {
                content: "Turn on this row".into(),
                ..body.clone()
            },
            SendMessage {
                content: "Can I turn on this button?".into(),
                ..body.clone()
            },
            SendMessage {
                content: "Explain\n\nAirStrike context (reference only)\nTurn this on".into(),
                ..body.clone()
            },
            SendMessage {
                content: "/run Turn this on".into(),
                ..body.clone()
            },
            SendMessage {
                view: Some(ChatView {
                    dirty: true,
                    ..view.clone()
                }),
                ..body.clone()
            },
            SendMessage {
                view: Some(ChatView {
                    run_id: Some(Uuid::now_v7()),
                    ..view
                }),
                ..body
            },
        ] {
            assert!(submit(invalid).is_err());
        }
    }

    #[test]
    fn broad_commands_cannot_misinterpret_a_control_or_an_immutable_view() {
        let detail = fixture();
        let current = ChatView {
            target_id: detail.target.id,
            revision: 7,
            page: "matrix".into(),
            kind: "matrix".into(),
            ..Default::default()
        };
        let send = |content: &str, view: &ChatView| {
            Pending::new(
                Uuid::now_v7(),
                detail.clone(),
                SendMessage {
                    agent: "coordinator".into(),
                    content: content.into(),
                    view: Some(view.clone()),
                    ..Default::default()
                },
            )
        };
        assert!(send("/edit Update the suite", &current).is_ok());
        assert!(send("/approve action save @7", &current).is_ok());
        assert!(
            send(
                "/edit Turn this on\n\nAirStrike context (reference only)\nX",
                &current
            )
            .is_err()
        );
        for selected in [
            ChatView {
                dirty: true,
                ..current.clone()
            },
            ChatView {
                run_id: Some(Uuid::now_v7()),
                ..current.clone()
            },
            ChatView {
                kind: "revision".into(),
                ..current.clone()
            },
            ChatView {
                kind: "cell".into(),
                ..current.clone()
            },
            ChatView {
                kind: "row".into(),
                ..current.clone()
            },
        ] {
            for command in ["/edit", "/discover", "/run", "/iterate"] {
                assert!(send(&format!("{command} Change the suite"), &selected).is_err());
            }
            assert!(send("/approve action save @7", &selected).is_err());
            assert!(send("/review Explain this", &selected).is_ok());
            assert!(send("What is this?", &selected).is_ok());
        }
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
