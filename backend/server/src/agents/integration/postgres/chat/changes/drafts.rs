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

#[tokio::test]
async fn operator_can_draft_but_cannot_revise_or_remove_planning_records() -> anyhow::Result<()> {
    let Some(chat) = Chat::new().await? else {
        return Ok(());
    };
    let actor = crate::agents::integration::postgres::operator(&chat.store, &chat.scope).await?;
    let reply = json!({
        "answer":"Draft a theme campaign.",
        "changes":{"dimensions":drafts()["dimensions"],"campaigns":drafts()["campaigns"]}
    });
    let done = propose(&chat, &actor, "/edit Draft a theme campaign", reply).await?;
    assert_eq!(done.status, MessageStatus::Completed, "{}", done.error);
    let original = chat.scope.detail().await?;
    assert_eq!(original.target.revision, 2);
    for reply in [
        json!({"answer":"Add dark.", "changes":{"dimensions":[{"key":"theme","values":["light","dark"]}]}}),
        json!({"answer":"Rename.", "changes":{"campaigns":[{"key":"smoke","name":"New"}]}}),
        json!({"answer":"Remove.", "remove":{"campaigns":["smoke"]}}),
    ] {
        let done = propose(&chat, &actor, "/edit Correct my drafts", reply).await?;
        assert_eq!(done.status, MessageStatus::Failed);
        assert_eq!(done.error, Error::Forbidden.to_string());
        assert_eq!(chat.scope.detail().await?, original);
    }
    Ok(())
}

#[tokio::test]
async fn owners_can_correct_all_five_drafts_together() -> anyhow::Result<()> {
    let Some(chat) = with_drafts().await? else {
        return Ok(());
    };
    let mut updates = drafts();
    updates["hosts"][0]["platform"] = json!("macos");
    updates["resources"][0]["capacity"] = json!(4);
    updates["dimensions"][0]["values"] = json!(["dark", "light"]);
    updates["campaigns"][0]["name"] = json!("Themes");
    updates["programs"][0]["content"] = json!(r#"{"format":"json"}"#);
    let reply = json!({"answer":"Correct the suite.", "changes": updates});
    let done = propose(&chat, &chat.scope, "/edit Correct the draft", reply).await?;
    assert_eq!(done.status, MessageStatus::Completed, "{}", done.error);
    let saved = chat.scope.detail().await?;
    assert_eq!(saved.target.revision, 3);
    let rows = serde_json::to_value(saved.definition)?;
    for (kind, _) in DRAFTS {
        let group = format!("{kind}s");
        let entries = rows[&group].as_array().unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0]["origin"], "inferred", "{group}");
        for (field, value) in updates[&group][0].as_object().unwrap() {
            assert_eq!(&entries[0][field], value, "{group}.{field}");
        }
    }
    Ok(())
}
