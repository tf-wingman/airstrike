use super::*;
use chrono::{DateTime, Utc};
use uuid::Uuid;

mod controls;

record!(Member {
    id: Uuid,
    name: String,
    access: Access
});
record!(ChangeMembership { access: Option<Access> });

record!(ProviderCatalog {
    provider: Provider, available: bool, message: String, version: String,
    models: Vec<ProviderModel>
});
record!(ProviderModel {
    id: String, name: String, efforts: Vec<String>, default_effort: Option<String>
});

choice!(MessageRole {
    User,
    Assistant,
    System
});
choice!(MessageStatus {
    Queued,
    Running,
    Completed,
    Interrupted,
    Failed,
    Uncertain
});

// Semantic focus in the client. Always treat the view as an untrusted
// reference. It cannot authorize edits or launches on its own.
record!(ChatView {
    target_id: Uuid, revision: i32, page: String, kind: String, key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    run_id: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    job_id: Option<Uuid>,
    column: String,
    config: Labels,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    from: Option<CellIntent>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    enabled: Option<bool>,
    dirty: bool
});
choice!(ChatAction {
    Enable,
    Disable,
    Toggle
});
record!(SendMessage {
    agent: String,
    content: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    view: Option<ChatView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    action: Option<ChatAction>
});
record!(Message {
    id: Uuid, target_id: Uuid, agent: String, actor: Uuid, role: MessageRole,
    content: String, status: MessageStatus, model: String, effort: String,
    created_at: DateTime<Utc>, updated_at: DateTime<Utc>, reply_to: Option<Uuid>, error: String
});

impl MessageStatus {
    pub fn active(self) -> bool {
        matches!(self, Self::Queued | Self::Running)
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn chat_input_cannot_assert_a_role_or_change_provider() {
        let parse = serde_json::from_str::<SendMessage>;
        assert!(parse(r#"{"agent":"coordinator","content":"Plan"}"#).is_ok());
        assert!(parse(r#"{"content":"Plan","role":"system"}"#).is_err());
        assert!(parse(r#"{"content":"Plan","model":"other"}"#).is_err());
    }

    #[test]
    fn view_is_optional_and_distinct_from_an_explicit_action() {
        let old = r#"{"agent":"coordinator","content":"Inspect this"}"#;
        let mut request: SendMessage = serde_json::from_str(old).unwrap();
        assert_eq!(serde_json::to_string(&request).unwrap(), old);
        request.view = Some(ChatView {
            target_id: Uuid::now_v7(),
            revision: 9,
            page: "matrix".into(),
            kind: "cell".into(),
            key: "export".into(),
            column: "action:open".into(),
            config: Labels::from([("format".into(), "pdf".into())]),
            from: Some(CellIntent::Off),
            ..Default::default()
        });
        let mut input = serde_json::to_value(&request).unwrap();
        assert!(input.get("action").is_none());
        assert_eq!(
            serde_json::from_value::<SendMessage>(input.clone()).unwrap(),
            request
        );
        input["view"]["action"] = serde_json::json!("enable");
        assert!(serde_json::from_value::<SendMessage>(input).is_err());
    }
}
