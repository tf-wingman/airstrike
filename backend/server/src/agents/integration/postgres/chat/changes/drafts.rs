use super::*;
use serde_json::{Value, json};

const DRAFTS: [(&str, &str); 5] = [
    ("host", "runner"),
    ("resource", "ram"),
    ("dimension", "theme"),
    ("campaign", "smoke"),
    ("program", "parse"),
];

fn drafts() -> Value {
    json!({
        "hosts":[{"key":"runner","test":true,"platform":"linux"}],
        "resources":[{"key":"ram","capacity":2,"unit":"GiB","disabled":true}],
        "dimensions":[{"key":"theme","values":["light"]}],
        "campaigns":[{"key":"smoke","name":"Smoke"}],
        "programs":[{"key":"parse","kind":"parser","parent":"result_parser","content":"{}"}]
    })
}

async fn propose(
    chat: &Chat,
    actor: &Scope,
    prompt: &str,
    reply: Value,
) -> anyhow::Result<Message> {
    chat.simulator.answer(&reply.to_string())?;
    let turn = chat.send_as(actor, Uuid::now_v7(), prompt).await?;
    chat.settled(turn.id).await
}

async fn with_drafts() -> anyhow::Result<Option<Chat>> {
    let Some(chat) = Chat::new().await? else {
        return Ok(None);
    };
    let reply = json!({"answer":"Draft the smoke suite.", "changes":drafts()});
    let done = propose(&chat, &chat.scope, "/edit Draft a smoke suite", reply).await?;
    assert_eq!(done.status, MessageStatus::Completed, "{}", done.error);
    Ok(Some(chat))
}

#[tokio::test]
async fn agent_drafts_persist_as_inferred_without_enabling_inventory() -> anyhow::Result<()> {
    let Some(chat) = with_drafts().await? else {
        return Ok(());
    };
    let saved = chat.scope.detail().await?;
    assert_eq!(saved.target.revision, 2);
    let rows = serde_json::to_value(&saved.definition)?;
    for (kind, key) in DRAFTS {
        let row = &rows[format!("{kind}s")][0];
        assert_eq!(row["key"], key);
        assert_eq!(row["origin"], "inferred", "{kind}");
    }
    assert!(saved.definition.hosts[0].binding.is_empty());
    assert!(saved.definition.resources[0].disabled);
    assert!(!saved.definition.programs[0].active);
    assert!(chat.scope.runs().await?.is_empty());
    Ok(())
}
