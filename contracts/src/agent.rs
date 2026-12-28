use super::*;
use chrono::{DateTime, Utc};
use uuid::Uuid;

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

record!(SendMessage {
    agent: String,
    content: String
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
}
